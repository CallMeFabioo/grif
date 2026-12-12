use super::*;
use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use windows::Win32::System::Ole::ReleaseStgMedium;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::GUID;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("grif-test-{:?}", GUID::new().unwrap()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn recording(&self) -> PathBuf {
        let file = self.0.join("ação 🎞.gif");
        fs::write(&file, b"GIF89a").unwrap();
        file
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn rename_rejects_paths_streams_and_devices() {
    for invalid in [
        "",
        " ",
        ".",
        "..",
        ".gif",
        "bad.",
        "bad ",
        "bad .gif",
        "bad\0hidden",
        "bad\n",
        r"..\outside",
        "/other",
        "a/b.gif",
        "C:relative",
        r"\\server\share",
        r"\\?\C:\other",
        "gif:stream",
        "x?y",
        "a|b",
        "con",
        "Nul.gif",
        "AUX.txt.gif",
        "pRn .gif",
        "conIN$.gif",
        "conOUT$",
        "com1.log.gif",
        "LPT9",
        "lpt².gif",
        "COM³",
    ] {
        assert!(gif_name(invalid).is_err(), "{invalid:?}");
    }
    assert!(gif_name(&"🎞".repeat(126)).is_err());
    assert_eq!(gif_name("COM12").unwrap(), "COM12.gif");
}

#[test]
fn rename_preserves_both_files_on_collision_and_stays_in_the_folder() {
    let dir = Scratch::new();
    let path = dir.recording();
    let existing = dir.0.join("taken.gif");
    fs::write(&existing, b"keep").unwrap();
    assert!(rename_gif(&path, "taken").is_err());
    assert_eq!(fs::read(existing).unwrap(), b"keep");
    assert_eq!(fs::read(&path).unwrap(), b"GIF89a");

    let new = rename_gif(&path, "Revisão 2.0.GIF").unwrap();
    assert_eq!(new, dir.0.join("Revisão 2.0.GIF"));
    assert!(!path.exists());
    assert_eq!(fs::read(&new).unwrap(), b"GIF89a");
    assert_eq!(rename_gif(&new, "final").unwrap(), dir.0.join("final.gif"));
}

#[test]
fn refuses_a_folder_or_a_non_gif_as_the_source() {
    let dir = Scratch::new();
    let folder = dir.0.join("misleading.gif");
    fs::create_dir(&folder).unwrap();
    let other = dir.0.join("other.txt");
    fs::write(&other, b"keep").unwrap();
    for path in [folder, other] {
        assert!(rename_gif(&path, "new").is_err());
        assert!(recycle_gif(&path).is_err());
        assert!(path.exists());
    }
}

#[test]
fn recycling_a_locked_file_leaves_the_recording_in_place() {
    let dir = Scratch::new();
    let path = dir.recording();
    let lock = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let result = recycle_gif(&path);
    drop(lock);
    assert!(result.is_err());
    assert_eq!(fs::read(path).unwrap(), b"GIF89a");
}

#[test]
fn shell_offers_one_unicode_file_without_using_the_clipboard() {
    let dir = Scratch::new();
    let path = dir.recording();
    with_item(&path, |item| {
        let data = file_data(item)?;
        // SAFETY: GetData renders CF_HDROP into the requested HGLOBAL.
        // DragQueryFileW borrows it only until we release the medium.
        let mut buffer = [0u16; 32768];
        let (count, len) = unsafe {
            let mut medium = data.GetData(&FILE_DROP)?;
            let handle = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(handle, u32::MAX, None);
            let len = DragQueryFileW(handle, 0, Some(&mut buffer));
            ReleaseStgMedium(&mut medium);
            (count, len)
        };
        assert_eq!(count, 1);
        // The Shell may expand an 8.3 alias in %TEMP%.
        let offered = PathBuf::from(OsString::from_wide(&buffer[..len as usize]));
        assert_eq!(
            offered.canonicalize().unwrap(),
            path.canonicalize().unwrap()
        );
        Ok(())
    })
    .unwrap();
}
