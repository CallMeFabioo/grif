//! Updates for an installed Grif, versioned with Semantic Versioning 2.0.0.
//!
//! `scripts/package-windows.ps1` publishes each release to a feed: a folder holding the
//! installer and `latest.json`, which names it. An installed release copy reads the feed now and
//! then and, when `latest.json` names a strictly newer version, offers it in the tray and About
//! window. Installing copies the setup out of the feed, checks its size and SHA-256, leaves a
//! note for the copy that starts next, and runs the setup silently.
//!
//! The feed is a folder: `update_source` in the settings, or the one the packaging script was
//! given with `-UpdateFeed` and built in. A default package has no feed, and such a copy never
//! looks. A URL can take its place later: `latest.json` reads the same from anywhere.
//!
//! Only installed release copies update: a development build (`cargo build`, without
//! `GRIF_RELEASE`) and a copy without the Inno uninstaller (`unins000.exe`) never look.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use semver::Version;
use serde::Deserialize;

use crate::settings::Settings;

/// The file in the feed that names the newest release.
pub const MANIFEST: &str = "latest.json";

/// The feed the packaging script baked in, only when it was given `-UpdateFeed`. A default
/// package has none, so no developer path ends up in a copy given to someone else.
const BUILT_IN_SOURCE: Option<&str> = option_env!("GRIF_UPDATE_SOURCE");

/// What About says, and the log, when there is no feed to read.
pub const NO_SOURCE: &str = "No update feed is configured.";

/// This binary's SemVer version, from `Cargo.toml`.
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("CARGO_PKG_VERSION is valid SemVer")
}

/// A release the feed offers, as `latest.json` describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The installer's file name, in the feed's folder.
    pub installer: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
    /// What changed, one line; may be empty.
    pub notes: String,
}

#[derive(Deserialize)]
struct RawRelease {
    version: String,
    installer: String,
    size: u64,
    sha256: String,
    #[serde(default)]
    notes: String,
}

impl Release {
    /// Reads the JSON manifest, rejecting anything a feed should not name.
    pub fn parse(text: &str) -> Result<Self, String> {
        let raw: RawRelease = serde_json::from_str(text).map_err(|e| format!("{MANIFEST}: {e}"))?;
        let version = Version::parse(&raw.version)
            .map_err(|_| format!("{MANIFEST}: '{}' is not a SemVer version", raw.version))?;
        let installer = raw.installer.trim();
        // A name, never a path: the installer must come from the feed's own folder. A colon
        // would make it drive-relative (`C:x.exe`) or name an alternate data stream.
        if installer.is_empty()
            || installer.contains(['/', '\\', ':'])
            || installer.contains("..")
            || !installer.to_ascii_lowercase().ends_with(".exe")
        {
            return Err(format!(
                "{MANIFEST}: 'installer' must be an .exe file name in the feed"
            ));
        }
        if raw.size == 0 {
            return Err(format!("{MANIFEST}: 'size' must be greater than zero"));
        }
        let sha256 = raw.sha256.to_ascii_lowercase();
        if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{MANIFEST}: 'sha256' must be 64 hex digits"));
        }
        Ok(Self {
            version,
            installer: installer.to_string(),
            size: raw.size,
            sha256,
            notes: raw.notes.trim().to_string(),
        })
    }

    /// Strictly newer than `current` according to SemVer 2.0.0 precedence (ignoring `+build`).
    pub fn is_newer_than(&self, current: &Version) -> bool {
        self.version.cmp_precedence(current).is_gt()
    }

    /// The version string as menus and messages show it (`0.1.1`).
    pub fn label(&self) -> String {
        self.version.to_string()
    }
}

/// Why this copy doesn't look for updates, when it doesn't.
pub fn unavailable() -> Option<&'static str> {
    if !crate::version::is_packaged() {
        return Some("Development build: updates are off.");
    }
    if !installed() {
        return Some("Install Grif to enable updates.");
    }
    None
}

/// Installed by the installer: its uninstaller sits beside the executable.
fn installed() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("unins000.exe").is_file()))
        .unwrap_or(false)
}

/// Where the feed is: `update_source` in the settings, else the one built in.
pub fn source(settings: &Settings) -> Option<PathBuf> {
    settings.update_source.clone().or_else(|| {
        BUILT_IN_SOURCE
            .filter(|source| !source.trim().is_empty())
            .map(PathBuf::from)
    })
}

/// What the feed offers, newer or not.
pub fn latest(source: &Path) -> Result<Release, String> {
    let manifest = source.join(MANIFEST);
    let text =
        std::fs::read_to_string(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    Release::parse(&text)
}

/// The feed's release when its SemVer version is strictly newer than this one.
pub fn check(source: &Path) -> Result<Option<Release>, String> {
    let release = latest(source)?;
    let current = current_version();
    Ok(release.is_newer_than(&current).then_some(release))
}

/// Where the installer is copied to and writes its log.
pub fn work_dir() -> PathBuf {
    std::env::temp_dir().join("Grif-update")
}

/// The steps an install reports to the About window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Copying the installer out of the feed.
    Downloading {
        done: u64,
        total: u64,
    },
    Verifying,
    /// The installer runs; this process ends when it asks.
    Installing,
}

/// [`install_with`], without following the steps.
pub fn install(source: &Path, release: &Release) -> Result<(), String> {
    install_with(source, release, |_| {})
}

/// Copies the installer out of the feed, checks its size and SHA-256, leaves a note for the
/// copy that starts next, and starts the installer silently. `step` hears each step. The
/// installer then asks the running Grif to close, replaces the files and starts it again.
pub fn install_with(
    source: &Path,
    release: &Release,
    mut step: impl FnMut(Stage),
) -> Result<(), String> {
    let dir = work_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let from = source.join(&release.installer);
    let to = dir.join(&release.installer);
    step(Stage::Downloading {
        done: 0,
        total: release.size,
    });
    let copied = copy_hashing(&from, &to, |done| {
        step(Stage::Downloading {
            done,
            total: release.size,
        })
    });
    let (size, sha256) = match copied {
        Ok(value) => value,
        Err(e) => {
            let _ = std::fs::remove_file(&to);
            return Err(e);
        }
    };
    step(Stage::Verifying);
    if size != release.size || sha256 != release.sha256 {
        let _ = std::fs::remove_file(&to);
        return Err(format!(
            "{} does not match {MANIFEST} (size or SHA-256)",
            release.installer
        ));
    }
    let log = dir.join("setup.log");
    leave_note(release, &log);
    Command::new(&to)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/NOCANCEL",
            "/relaunch=1",
        ])
        .arg(format!("/LOG={}", log.display()))
        .spawn()
        .map_err(|e| {
            forget_note();
            format!("{}: {e}", to.display())
        })?;
    eprintln!(
        "update: installing {} (log: {})",
        release.label(),
        log.display()
    );
    step(Stage::Installing);
    Ok(())
}

/// Copies `from` to `to` in pieces, telling `copied` the bytes so far; returns the size and the
/// SHA-256 of what was written.
fn copy_hashing(
    from: &Path,
    to: &Path,
    mut copied: impl FnMut(u64),
) -> Result<(u64, String), String> {
    use sha2::Digest;

    let mut input = std::fs::File::open(from).map_err(|e| format!("{}: {e}", from.display()))?;
    let mut output = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = input
            .read(&mut buffer)
            .map_err(|e| format!("{}: {e}", from.display()))?;
        if n == 0 {
            break;
        }
        output
            .write_all(&buffer[..n])
            .map_err(|e| format!("{}: {e}", to.display()))?;
        hasher.update(&buffer[..n]);
        done += n as u64;
        copied(done);
    }
    Ok((
        done,
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    ))
}

/// How the last update went, read by the copy the installer started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done {
        label: String,
        notes: String,
    },
    /// This copy isn't the version that was being installed.
    Failed {
        label: String,
        log: String,
    },
}

/// The note an update leaves for the copy that starts after it.
fn note_path() -> Option<PathBuf> {
    crate::settings::config_path()
        .parent()
        .map(|dir| dir.join("update-pending"))
}

fn leave_note(release: &Release, log: &Path) {
    let Some(path) = note_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text = format!(
        "version={}\nnotes={}\nlog={}\n",
        release.version,
        release.notes,
        log.display()
    );
    if let Err(e) = std::fs::write(&path, text) {
        eprintln!("update: {}: {e}", path.display());
    }
}

fn forget_note() {
    if let Some(path) = note_path() {
        let _ = std::fs::remove_file(path);
    }
}

/// The note the last update left, if one is there and recent (an hour), read once.
pub fn take_outcome() -> Option<Outcome> {
    let path = note_path()?;
    let fresh = std::fs::metadata(&path)
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .is_ok_and(|age| age.as_secs() < 3600);
    let text = std::fs::read_to_string(&path).ok();
    let _ = std::fs::remove_file(&path);
    if !fresh {
        return None;
    }
    outcome(&text?, &current_version())
}

fn outcome(note: &str, current: &Version) -> Option<Outcome> {
    let get = |key: &str| {
        note.lines()
            .find_map(|line| {
                line.strip_prefix(key)
                    .and_then(|rest| rest.strip_prefix('='))
            })
            .unwrap_or("")
            .to_string()
    };
    let wanted = Version::parse(&get("version")).ok()?;
    let label = wanted.to_string();
    Some(if current.cmp_precedence(&wanted).is_eq() {
        Outcome::Done {
            label,
            notes: get("notes"),
        }
    } else {
        Outcome::Failed {
            label,
            log: get("log"),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    fn manifest(version: &str) -> String {
        format!(
            r#"{{"version":"{version}","installer":"Grif-{version}-windows-x64-setup.exe","size":4,"sha256":"{}","notes":"App icon"}}"#,
            SHA.to_uppercase()
        )
    }

    #[test]
    fn the_manifest_reads_and_refuses_what_is_missing_or_invalid() {
        let release = Release::parse(&manifest("0.1.1")).unwrap();
        assert_eq!(release.version, Version::new(0, 1, 1));
        assert_eq!(release.size, 4);
        assert_eq!(release.sha256, SHA);
        assert_eq!(release.notes, "App icon");

        assert!(Release::parse("{}").unwrap_err().contains("missing field"));
        assert!(
            Release::parse(&manifest("not-semver"))
                .unwrap_err()
                .contains("SemVer")
        );
        assert!(
            Release::parse(
                &manifest("0.1.1").replace("Grif-0.1.1-windows-x64-setup.exe", "..\\evil.exe")
            )
            .is_err(),
            "only a name in the feed"
        );
        assert!(
            Release::parse(&manifest("0.1.1").replace(&SHA.to_uppercase(), "abc")).is_err(),
            "a short hash is refused"
        );
        assert!(
            Release::parse(&manifest("0.1.1").replace(r#""size":4"#, r#""size":0"#)).is_err(),
            "an empty installer is refused"
        );
    }

    /// Found by the tear-pbt property `an_accepted_installer_is_a_file_in_the_feed_folder`: on
    /// Windows, `C:evil.exe` is drive-relative, so joining it to the feed (or to the work folder
    /// it is copied into) leaves that folder.
    #[test]
    fn an_installer_name_with_a_drive_or_stream_is_refused() {
        for name in ["C:evil.exe", "a:.exe", "Grif.exe:hidden.exe"] {
            assert!(
                Release::parse(
                    &manifest("0.1.1").replace("Grif-0.1.1-windows-x64-setup.exe", name)
                )
                .is_err(),
                "{name} must be refused"
            );
        }
    }

    #[test]
    fn strict_semver_decides_whether_a_release_is_newer() {
        let v = |s: &str| Version::parse(s).unwrap();
        let release = Release::parse(&manifest("0.1.1")).unwrap();
        assert!(release.is_newer_than(&v("0.1.0")));
        assert!(
            !release.is_newer_than(&v("0.1.1")),
            "same version is never newer"
        );
        assert!(!release.is_newer_than(&v("0.1.2")));
        assert!(
            Release::parse(&manifest("0.2.0"))
                .unwrap()
                .is_newer_than(&v("0.1.9"))
        );
        assert!(
            Release::parse(&manifest("1.0.0"))
                .unwrap()
                .is_newer_than(&v("0.9.9"))
        );
        assert!(
            Release::parse(&manifest("1.0.0"))
                .unwrap()
                .is_newer_than(&v("1.0.0-rc.1"))
        );
        assert!(
            !Release::parse(&manifest("0.1.1+20261129"))
                .unwrap()
                .is_newer_than(&v("0.1.1+20261128")),
            "build metadata has no precedence"
        );
    }

    #[test]
    fn check_offers_only_a_strictly_newer_release() {
        let dir = std::env::temp_dir().join(format!("grif-feed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(MANIFEST);
        let current = current_version();
        let newer = format!("{}.{}.{}", current.major, current.minor, current.patch + 1);
        std::fs::write(&path, manifest(&newer)).unwrap();
        let offered = check(&dir).unwrap().expect("a newer release");
        assert_eq!(offered.label(), newer);
        std::fs::write(&path, manifest(&current.to_string())).unwrap();
        assert!(
            check(&dir).unwrap().is_none(),
            "the current version is not an update"
        );
        std::fs::write(&path, manifest("0.0.1")).unwrap();
        assert!(
            check(&dir).unwrap().is_none(),
            "an older version is not an update"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_copy_reports_its_progress_and_hash() {
        let dir = std::env::temp_dir().join(format!("grif-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a"), vec![7u8; 600 * 1024]).unwrap();
        let mut seen = Vec::new();
        let (size, hash) =
            copy_hashing(&dir.join("a"), &dir.join("b"), |done| seen.push(done)).unwrap();
        assert_eq!(size, 600 * 1024);
        assert_eq!(seen, [256 * 1024, 512 * 1024, 600 * 1024]);
        use sha2::Digest;
        let expected: String = sha2::Sha256::digest(vec![7u8; 600 * 1024])
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(hash, expected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_installer_that_does_not_match_is_refused() {
        let feed = std::env::temp_dir().join(format!("grif-feed-refuse-{}", std::process::id()));
        std::fs::create_dir_all(&feed).unwrap();
        std::fs::write(
            feed.join("Grif-0.1.1-windows-x64-setup.exe"),
            b"not the installer",
        )
        .unwrap();
        let release = Release::parse(&manifest("0.1.1")).unwrap();
        let error = install(&feed, &release).unwrap_err();
        assert!(error.contains("does not match"), "{error}");
        let _ = std::fs::remove_dir_all(&feed);
    }

    #[test]
    fn the_copy_that_starts_next_reads_how_the_update_went() {
        let v = |s: &str| Version::parse(s).unwrap();
        let note = "version=0.1.2\nnotes=App icon\nlog=C:/t/setup.log\n";
        assert_eq!(
            outcome(note, &v("0.1.2")),
            Some(Outcome::Done {
                label: "0.1.2".into(),
                notes: "App icon".into()
            })
        );
        assert_eq!(
            outcome(note, &v("0.1.1")),
            Some(Outcome::Failed {
                label: "0.1.2".into(),
                log: "C:/t/setup.log".into()
            })
        );
        assert_eq!(outcome("notes=x\n", &v("0.1.1")), None);
    }

    #[test]
    fn the_feed_is_the_settings_one_else_only_one_built_in_on_request() {
        let mut settings = Settings::default();
        match option_env!("GRIF_UPDATE_SOURCE").filter(|s| !s.trim().is_empty()) {
            // A plain build (and a default package) knows no feed: nothing to poll.
            None => assert_eq!(source(&settings), None),
            Some(built_in) => assert_eq!(source(&settings), Some(PathBuf::from(built_in))),
        }
        let chosen = PathBuf::from(r"\\nas\grif-updates");
        settings.update_source = Some(chosen.clone());
        assert_eq!(source(&settings), Some(chosen));
    }

    #[test]
    fn the_current_version_is_the_cargo_version() {
        assert_eq!(current_version().to_string(), crate::version::current());
    }
}

/// Properties of what a feed may name (tear-pbt): the unit tests above try a few bad manifests,
/// these try names and hashes built from the characters that matter.
#[cfg(test)]
mod properties {
    use super::*;
    use std::path::Path;
    use tear_pbt::prelude::*;

    const FEED: &str = r"\\server\feed";

    fn from(chars: &'static str, len: std::ops::RangeInclusive<usize>) -> Gen<String> {
        let one = r#gen::one_of(chars.chars().map(r#gen::constant));
        r#gen::string_of(one, len)
    }

    fn manifest(installer: &str, sha256: &str) -> String {
        serde_json::json!({
            "version": "1.2.3",
            "installer": installer,
            "size": 1,
            "sha256": sha256,
        })
        .to_string()
    }

    const SHA: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    #[tear_pbt::test(runs = 2000)]
    fn an_accepted_installer_is_a_file_in_the_feed_folder() {
        // Letters, dots, spaces and every character with a meaning in a Windows path.
        let stem = from(r"aZ. :/\?*", 0..=6);
        let ext = r#gen::one_of([".exe", ".EXE", ".ExE", "", ".exe "].map(r#gen::constant));
        property((stem, ext), |_cx, (stem, ext)| {
            let name = format!("{stem}{ext}");
            if let Ok(release) = Release::parse(&manifest(&name, SHA)) {
                let path = Path::new(FEED).join(&release.installer);
                prop_assert_eq!(path.parent(), Some(Path::new(FEED)), "{name:?}");
                prop_assert_eq!(
                    path.file_name().and_then(|n| n.to_str()),
                    Some(release.installer.as_str())
                );
                prop_assert!(release.installer.to_ascii_lowercase().ends_with(".exe"));
            }
        })
        .check();
    }

    #[tear_pbt::test(runs = 2000)]
    fn an_accepted_hash_is_64_lowercase_hex_digits() {
        // Mostly hex digits of either case around the right length, sometimes with a stray
        // character (non-hex, a space, a two-byte letter).
        let sha = r#gen::frequency([
            (4, from("0123456789abcdefABCDEF", 62..=66)),
            (1, from("0123456789abcdefABCDEFgx é", 62..=66)),
        ]);
        property(sha, |_cx, sha| {
            match Release::parse(&manifest("Grif-setup.exe", &sha)) {
                Ok(release) => {
                    prop_assert_eq!(release.sha256.len(), 64);
                    prop_assert!(
                        release
                            .sha256
                            .bytes()
                            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    );
                    prop_assert_eq!(release.sha256, sha.to_ascii_lowercase());
                }
                Err(_) => prop_assert!(
                    sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()),
                    "a valid hash was refused: {sha:?}"
                ),
            }
        })
        .check();
    }
}
