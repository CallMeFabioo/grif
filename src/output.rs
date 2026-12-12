//! Output files: temp file in the same folder, publish with a unique name without overwriting,
//! cleanup on error/cancellation, and recovery of orphaned temp files.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const TEMP_PREFIX: &str = ".grif-";
const TEMP_SUFFIX: &str = ".gif.part";

/// Local date/time used in the file name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Stamp {
    pub fn base_name(&self) -> String {
        format!(
            "grif-{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// Temp file being written. Removed on `Drop` if not published.
#[derive(Debug)]
pub struct TempGif {
    path: PathBuf,
    dir: PathBuf,
    published: bool,
}

impl TempGif {
    pub fn create(dir: &Path, unique: u64) -> io::Result<(Self, File)> {
        fs::create_dir_all(dir)?;
        let path = dir.join(format!(
            "{TEMP_PREFIX}{}-{unique}{TEMP_SUFFIX}",
            std::process::id()
        ));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok((
            Self {
                path,
                dir: dir.to_path_buf(),
                published: false,
            },
            file,
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Moves the temp file to `grif-<date>.gif` (or `-2`, `-3`…) without overwriting anything.
    /// The file must already be closed and complete.
    pub fn publish(self, stamp: Stamp) -> io::Result<PathBuf> {
        self.publish_as(OsStr::new(&stamp.base_name()), "gif", None)
    }

    /// Reserve distinct temporary IDs for edits and optimizations, even if
    /// a recording is still draining its encoder in the same folder.
    pub(crate) fn export(input: &Path) -> io::Result<(Self, File)> {
        let dir = input.parent().ok_or(io::ErrorKind::InvalidInput)?;
        static NEXT: AtomicU64 = AtomicU64::new(1 << 63);
        loop {
            match Self::create(dir, NEXT.fetch_add(1, Ordering::Relaxed)) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                result => return result,
            }
        }
    }

    pub(crate) fn publish_export(
        self,
        input: &Path,
        suffix: &str,
        extension: &str,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, String> {
        let mut stem = input.file_stem().ok_or("Missing file name")?.to_owned();
        stem.push(format!("-{suffix}"));
        self.publish_as(&stem, extension, Some(cancel))
            .map_err(|e| e.to_string())
    }

    fn publish_as(
        mut self,
        base: &OsStr,
        extension: &str,
        cancel: Option<&AtomicBool>,
    ) -> io::Result<PathBuf> {
        for n in 1..10_000u32 {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            let mut name = base.to_owned();
            if n > 1 {
                name.push(format!("-{n}"));
            }
            name.push(format!(".{extension}"));
            let target = self.dir.join(name);
            match move_new(&self.path, &target) {
                Ok(()) => {
                    self.published = true;
                    return Ok(target);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) if fs::symlink_metadata(&target).is_ok() => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "no available file name",
        ))
    }
}

/// Atomic same-directory rename. Refuse to replace an existing entry, including
/// one created concurrently. Does not require hard link support on Windows.
#[cfg(windows)]
pub(crate) fn move_new(source: &Path, target: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    use windows::core::HSTRING;
    // SAFETY: live UTF-16 buffers, no replace or copy flags.
    unsafe {
        MoveFileExW(
            &HSTRING::from(source),
            &HSTRING::from(target),
            MOVE_FILE_FLAGS::default(),
        )
    }
    .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xffff))
}

#[cfg(not(windows))]
fn move_new(source: &Path, target: &Path) -> io::Result<()> {
    fs::hard_link(source, target)?;
    fs::remove_file(source)
}

impl Drop for TempGif {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Removes temp files left by interrupted runs. Returns how many were removed.
pub fn clean_orphans(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with(TEMP_PREFIX) && name.ends_with(TEMP_SUFFIX)
        })
        .filter(|e| fs::remove_file(e.path()).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("grif-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    const STAMP: Stamp = Stamp {
        year: 2026,
        month: 11,
        day: 10,
        hour: 9,
        minute: 5,
        second: 3,
    };

    #[test]
    fn publishes_with_unique_name_without_overwriting() {
        let d = tmpdir("unique");
        fs::write(d.join("grif-20261110-090503.gif"), b"old").unwrap();
        let (t, mut f) = TempGif::create(&d, 1).unwrap();
        f.write_all(b"new").unwrap();
        drop(f);
        let p = t.publish(STAMP).unwrap();
        assert_eq!(p.file_name().unwrap(), "grif-20261110-090503-2.gif");
        assert_eq!(fs::read(&p).unwrap(), b"new");
        assert_eq!(
            fs::read(d.join("grif-20261110-090503.gif")).unwrap(),
            b"old"
        );
        assert_eq!(clean_orphans(&d), 0, "no temporary files remain");
    }

    /// Found by the tear model-based test (examples/tear_pipeline.rs): on Windows, creating a
    /// file over an existing directory fails with "access denied", not "already exists", so a
    /// folder named like the GIF made publishing fail and the recording was lost.
    #[test]
    fn a_directory_with_the_gif_name_is_skipped_like_a_file() {
        let d = tmpdir("dirname");
        fs::create_dir(d.join("grif-20261110-090503.gif")).unwrap();
        let (t, mut f) = TempGif::create(&d, 1).unwrap();
        f.write_all(b"new").unwrap();
        drop(f);
        let p = t.publish(STAMP).unwrap();
        assert_eq!(p.file_name().unwrap(), "grif-20261110-090503-2.gif");
        assert_eq!(fs::read(&p).unwrap(), b"new");
        assert!(d.join("grif-20261110-090503.gif").is_dir());
        assert_eq!(clean_orphans(&d), 0, "no temporary files remain");
    }

    #[test]
    fn unpublished_temporary_file_is_removed() {
        let d = tmpdir("cancel");
        let (t, f) = TempGif::create(&d, 7).unwrap();
        let path = t.path().to_path_buf();
        drop(f);
        assert!(path.exists());
        drop(t);
        assert!(!path.exists());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
    }

    #[test]
    fn orphaned_files_are_cleaned_and_other_files_are_preserved() {
        let d = tmpdir("orphans");
        fs::write(d.join(".grif-1-2.gif.part"), b"x").unwrap();
        fs::write(d.join("user.gif"), b"y").unwrap();
        assert_eq!(clean_orphans(&d), 1);
        assert!(d.join("user.gif").exists());
    }

    #[test]
    fn creation_failure_in_invalid_folder_is_reported() {
        let d = tmpdir("invalid");
        let file = d.join("not-a-directory");
        fs::write(&file, b"").unwrap();
        assert!(TempGif::create(&file, 1).is_err());
    }
}
