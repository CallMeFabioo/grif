//! Updates for an installed Grif, versioned with Semantic Versioning 2.0.0.
//!
//! `scripts/package-windows.ps1` publishes each release to a feed: the installer, `latest.json`,
//! which names it, and `latest.json.sig`, the manifest's Ed25519 signature. An installed release
//! copy reads the feed now and then and, when a correctly signed `latest.json` names a strictly
//! newer version, offers it in the tray and About window. Installing downloads the setup, checks
//! its size and SHA-256 (which the signed manifest vouches for), leaves a note for the copy that
//! starts next, and runs the setup silently.
//!
//! The feed is this project's GitHub releases ([`GITHUB_FEED`]) unless `update_source` in the
//! settings, or `-UpdateFeed` at packaging time, names another: a folder or an `https://` URL.
//! Every feed must carry a signature made by the key whose public half is [`PUBLIC_KEY`]; a feed
//! anyone else can write to cannot make Grif install something else.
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

/// The manifest's signature: 128 hex digits (64 bytes of Ed25519), beside it in the feed.
pub const SIGNATURE: &str = "latest.json.sig";

/// Where installed copies look by default: the newest release on GitHub. Each release carries
/// the setup, `latest.json` and `latest.json.sig` as assets.
pub const GITHUB_FEED: &str = "https://github.com/CallMeFabioo/grif/releases/latest/download/";

/// The public half of the release signing key (`examples/release_sign.rs`). Only manifests it
/// verifies are read.
/// Hex: 541f5917708f922dc9f4913b40e968e2e1ff3c11f77f3b3a873761046bbce43e
const PUBLIC_KEY: [u8; 32] = [
    0x54, 0x1f, 0x59, 0x17, 0x70, 0x8f, 0x92, 0x2d, 0xc9, 0xf4, 0x91, 0x3b, 0x40, 0xe9, 0x68, 0xe2,
    0xe1, 0xff, 0x3c, 0x11, 0xf7, 0x7f, 0x3b, 0x3a, 0x87, 0x37, 0x61, 0x04, 0x6b, 0xbc, 0xe4, 0x3e,
];

/// Bounds on what a feed may make Grif read before anything is verified.
const MANIFEST_LIMIT: u64 = 64 * 1024;
const SIGNATURE_LIMIT: u64 = 1024;

/// A feed the packaging script baked in with `-UpdateFeed`, in place of [`GITHUB_FEED`].
const BUILT_IN_SOURCE: Option<&str> = option_env!("GRIF_UPDATE_SOURCE");

/// What About says, and the log, when there is no feed to read.
pub const NO_SOURCE: &str = "No update feed is configured.";

/// Where releases are published: a folder (local or a share) or an `https://` base URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Feed {
    Folder(PathBuf),
    /// Base URL ending in `/`; a file's URL is the base followed by its name.
    Web(String),
}

impl Feed {
    /// A folder path, or an `https://` URL; any other scheme is refused.
    pub fn parse(source: &str) -> Result<Self, String> {
        let source = source.trim();
        if source.is_empty() {
            return Err(NO_SOURCE.into());
        }
        let lower = source.to_ascii_lowercase();
        if lower.starts_with("https://") {
            let base = if source.ends_with('/') {
                source.to_string()
            } else {
                format!("{source}/")
            };
            crate::net::HttpsUrl::parse(&base)?;
            return Ok(Self::Web(base));
        }
        if lower.contains("://") {
            return Err(format!("{source}: an update feed URL must use https://"));
        }
        Ok(Self::Folder(PathBuf::from(source)))
    }

    /// The feed's location, for messages.
    pub fn describe(&self) -> String {
        match self {
            Self::Folder(dir) => dir.display().to_string(),
            Self::Web(base) => base.clone(),
        }
    }

    /// Network feeds are polled seldom; a folder is cheap to read.
    pub fn is_web(&self) -> bool {
        matches!(self, Self::Web(_))
    }

    /// Opens one of the feed's files for reading, refusing more than `limit` bytes.
    fn open(&self, name: &str, limit: u64) -> Result<Box<dyn Read>, String> {
        match self {
            Self::Folder(dir) => {
                let path = dir.join(name);
                let file =
                    std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(Box::new(file.take(limit.saturating_add(1))))
            }
            Self::Web(base) => Ok(Box::new(crate::net::get(&format!("{base}{name}"), limit)?)),
        }
    }

    /// Reads one small file whole.
    fn read(&self, name: &str, limit: u64) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        self.open(name, limit)?
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{name}: {e}"))?;
        if bytes.len() as u64 > limit {
            return Err(format!("{name} is larger than {limit} bytes"));
        }
        Ok(bytes)
    }
}

/// Checks that `signature` (the text of `latest.json.sig`) is the release key's signature of
/// exactly these `manifest` bytes.
pub fn verify(manifest: &[u8], signature: &[u8]) -> Result<(), String> {
    verify_with(&PUBLIC_KEY, manifest, signature)
}

fn verify_with(key: &[u8; 32], manifest: &[u8], signature: &[u8]) -> Result<(), String> {
    let refused = || format!("{MANIFEST} is not signed by Grif's release key");
    let text = std::str::from_utf8(signature)
        .map_err(|_| refused())?
        .trim();
    if text.len() != 128 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(refused());
    }
    let mut bytes = [0u8; 64];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).map_err(|_| refused())?;
    }
    ed25519_compact::PublicKey::new(*key)
        .verify(manifest, &ed25519_compact::Signature::new(bytes))
        .map_err(|_| refused())
}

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

/// Where the feed is: `update_source` in the settings, else one built in with `-UpdateFeed`,
/// else [`GITHUB_FEED`]. A setting that names no valid feed (say, an `http://` URL) means none.
pub fn source(settings: &Settings) -> Option<Feed> {
    if let Some(chosen) = settings
        .update_source
        .as_ref()
        .filter(|s| !s.as_os_str().is_empty())
    {
        return Feed::parse(&chosen.to_string_lossy())
            .map_err(|e| eprintln!("update: update_source: {e}"))
            .ok();
    }
    let built_in = BUILT_IN_SOURCE
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(GITHUB_FEED);
    Feed::parse(built_in).ok()
}

/// What the feed offers, newer or not, once its signature checks out.
pub fn latest(feed: &Feed) -> Result<Release, String> {
    latest_with(feed, &PUBLIC_KEY)
}

fn latest_with(feed: &Feed, key: &[u8; 32]) -> Result<Release, String> {
    let manifest = feed.read(MANIFEST, MANIFEST_LIMIT)?;
    let signature = feed
        .read(SIGNATURE, SIGNATURE_LIMIT)
        .map_err(|e| format!("{e} ({MANIFEST} must come signed)"))?;
    verify_with(key, &manifest, &signature)?;
    let text = std::str::from_utf8(&manifest).map_err(|_| format!("{MANIFEST}: not UTF-8"))?;
    Release::parse(text)
}

/// The feed's release when its SemVer version is strictly newer than this one.
pub fn check(feed: &Feed) -> Result<Option<Release>, String> {
    check_with(feed, &PUBLIC_KEY)
}

fn check_with(feed: &Feed, key: &[u8; 32]) -> Result<Option<Release>, String> {
    let release = latest_with(feed, key)?;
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
    /// Downloading (or copying) the installer out of the feed.
    Downloading {
        done: u64,
        total: u64,
    },
    Verifying,
    /// The installer runs; this process ends when it asks.
    Installing,
}

/// [`install_with`], without following the steps.
pub fn install(feed: &Feed, release: &Release) -> Result<(), String> {
    install_with(feed, release, |_| {})
}

/// Downloads the installer from the feed, checks its size and SHA-256, leaves a note for the
/// copy that starts next, and starts the installer silently. `step` hears each step. The
/// installer then asks the running Grif to close, replaces the files and starts it again.
pub fn install_with(
    feed: &Feed,
    release: &Release,
    mut step: impl FnMut(Stage),
) -> Result<(), String> {
    let dir = work_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let to = dir.join(&release.installer);
    step(Stage::Downloading {
        done: 0,
        total: release.size,
    });
    // Never more than the manifest's size: a bigger file is refused while it downloads.
    let copied = feed
        .open(&release.installer, release.size)
        .and_then(|from| {
            copy_hashing(from, &release.installer, &to, release.size, |done| {
                step(Stage::Downloading {
                    done,
                    total: release.size,
                })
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

/// Copies `input` to `to` in pieces, telling `copied` the bytes so far; returns the size and the
/// SHA-256 of what was written. More than `limit` bytes is an error.
fn copy_hashing(
    mut input: impl Read,
    name: &str,
    to: &Path,
    limit: u64,
    mut copied: impl FnMut(u64),
) -> Result<(u64, String), String> {
    use sha2::Digest;

    let mut output = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = input
            .read(&mut buffer)
            .map_err(|e| format!("{name}: {e}"))?;
        if n == 0 {
            break;
        }
        if done + n as u64 > limit {
            return Err(format!(
                "{name} is larger than {MANIFEST} says ({limit} bytes)"
            ));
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

    /// A key pair for tests; the app's own key never signs test manifests.
    fn test_key() -> ed25519_compact::KeyPair {
        ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7u8; 32]))
    }

    fn sign(manifest: &str) -> String {
        let signature = test_key().sk.sign(manifest.as_bytes(), None);
        signature
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            + "\n"
    }

    fn public() -> [u8; 32] {
        *test_key().pk
    }

    /// A feed folder holding `manifest`, signed with the test key.
    fn feed_with(name: &str, manifest: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("grif-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST), manifest).unwrap();
        std::fs::write(dir.join(SIGNATURE), sign(manifest)).unwrap();
        dir
    }

    #[test]
    fn check_offers_only_a_strictly_newer_release() {
        let current = current_version();
        let newer = format!("{}.{}.{}", current.major, current.minor, current.patch + 1);
        let dir = feed_with("feed", &manifest(&newer));
        let feed = Feed::Folder(dir.clone());
        let offered = check_with(&feed, &public())
            .unwrap()
            .expect("a newer release");
        assert_eq!(offered.label(), newer);
        for (version, why) in [
            (current.to_string(), "the current version is not an update"),
            ("0.0.1".to_string(), "an older version is not an update"),
        ] {
            std::fs::write(dir.join(MANIFEST), manifest(&version)).unwrap();
            std::fs::write(dir.join(SIGNATURE), sign(&manifest(&version))).unwrap();
            assert!(check_with(&feed, &public()).unwrap().is_none(), "{why}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_manifest_without_a_valid_signature_is_refused() {
        let text = manifest("9.9.9");
        let dir = feed_with("unsigned", &text);
        let feed = Feed::Folder(dir.clone());
        assert!(latest_with(&feed, &public()).is_ok());

        // Signed by another key: the one built into the app does not vouch for it.
        assert!(latest_with(&feed, &[3u8; 32]).is_err());
        assert!(
            check(&feed).unwrap_err().contains("not signed"),
            "the release key never signs test manifests"
        );
        // One character changed after signing.
        std::fs::write(dir.join(MANIFEST), text.replace("9.9.9", "9.9.8")).unwrap();
        assert!(
            latest_with(&feed, &public())
                .unwrap_err()
                .contains("not signed")
        );
        // Truncated or missing signature.
        std::fs::write(dir.join(MANIFEST), &text).unwrap();
        std::fs::write(dir.join(SIGNATURE), &sign(&text)[..100]).unwrap();
        assert!(latest_with(&feed, &public()).is_err());
        std::fs::remove_file(dir.join(SIGNATURE)).unwrap();
        assert!(
            latest_with(&feed, &public())
                .unwrap_err()
                .contains("must come signed")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_oversized_manifest_is_refused_before_it_is_parsed() {
        let padded = manifest("9.9.9").replace(
            r#""notes":"App icon""#,
            &format!(r#""notes":"{}""#, "x".repeat(MANIFEST_LIMIT as usize)),
        );
        let dir = feed_with("big", &padded);
        let error = latest_with(&Feed::Folder(dir.clone()), &public()).unwrap_err();
        assert!(error.contains("larger than"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_feed_is_a_folder_or_an_https_url() {
        assert_eq!(
            Feed::parse(GITHUB_FEED),
            Ok(Feed::Web(GITHUB_FEED.to_string()))
        );
        assert_eq!(
            Feed::parse("https://example.com/grif"),
            Ok(Feed::Web("https://example.com/grif/".into())),
            "a base URL gains its final slash"
        );
        assert_eq!(
            Feed::parse(r"\\nas\grif-updates"),
            Ok(Feed::Folder(PathBuf::from(r"\\nas\grif-updates")))
        );
        assert_eq!(
            Feed::parse(r" C:\Grif\updates "),
            Ok(Feed::Folder(PathBuf::from(r"C:\Grif\updates")))
        );
        for bad in [
            "http://example.com/feed",
            "ftp://example.com/feed",
            "",
            "  ",
        ] {
            assert!(Feed::parse(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn the_copy_reports_its_progress_and_hash() {
        let dir = std::env::temp_dir().join(format!("grif-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let data = vec![7u8; 600 * 1024];
        let mut seen = Vec::new();
        let (size, hash) = copy_hashing(&data[..], "a", &dir.join("b"), 600 * 1024, |done| {
            seen.push(done)
        })
        .unwrap();
        assert_eq!(size, 600 * 1024);
        assert_eq!(seen, [256 * 1024, 512 * 1024, 600 * 1024]);
        let error = copy_hashing(&data[..], "a", &dir.join("c"), 600 * 1024 - 1, |_| {});
        assert!(
            error.unwrap_err().contains("larger than"),
            "a download bigger than the manifest says stops"
        );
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
        let setup = feed.join("Grif-0.1.1-windows-x64-setup.exe");
        let release = Release::parse(&manifest("0.1.1")).unwrap();
        // The right size, other bytes: the hash gives it away.
        std::fs::write(&setup, b"evil").unwrap();
        let error = install(&Feed::Folder(feed.clone()), &release).unwrap_err();
        assert!(error.contains("does not match"), "{error}");
        // Bigger than the manifest says: refused while it downloads.
        std::fs::write(&setup, b"not the installer").unwrap();
        let error = install(&Feed::Folder(feed.clone()), &release).unwrap_err();
        assert!(error.contains("larger than"), "{error}");
        assert!(
            !work_dir().join(&release.installer).exists(),
            "a refused download leaves nothing behind"
        );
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
    fn the_feed_is_the_settings_one_else_the_built_in_one_else_github() {
        let mut settings = Settings::default();
        match option_env!("GRIF_UPDATE_SOURCE").filter(|s| !s.trim().is_empty()) {
            None => assert_eq!(
                source(&settings),
                Some(Feed::Web(GITHUB_FEED.into())),
                "a plain build and a default package follow the GitHub releases"
            ),
            Some(built_in) => assert_eq!(source(&settings), Feed::parse(built_in).ok()),
        }
        settings.update_source = Some(PathBuf::from(r"\\nas\grif-updates"));
        assert_eq!(
            source(&settings),
            Some(Feed::Folder(PathBuf::from(r"\\nas\grif-updates")))
        );
        settings.update_source = Some(PathBuf::from("https://example.com/grif/"));
        assert_eq!(
            source(&settings),
            Some(Feed::Web("https://example.com/grif/".into()))
        );
        settings.update_source = Some(PathBuf::from("http://example.com/grif/"));
        assert_eq!(source(&settings), None, "plain http is never read");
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

    #[tear_pbt::test(runs = 1000)]
    fn any_changed_byte_in_the_manifest_or_its_signature_is_refused() {
        let pair = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([9u8; 32]));
        let key = *pair.pk;
        let bytes = r#gen::vec(r#gen::i64_range(0..=255), 1..=200);
        let at = r#gen::i64_range(0..=10_000);
        let mask = r#gen::i64_range(1..=255);
        property((bytes, at, mask), move |_cx, (bytes, at, mask)| {
            let manifest: Vec<u8> = bytes.iter().map(|&b| b as u8).collect();
            let signature: Vec<u8> = pair
                .sk
                .sign(&manifest, None)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
                .into_bytes();
            prop_assert!(verify_with(&key, &manifest, &signature).is_ok());
            // One byte of the manifest, or one hex digit of the signature, changed.
            let at = at as usize % (manifest.len() + signature.len());
            let (mut m, mut s) = (manifest.clone(), signature.clone());
            if at < m.len() {
                m[at] ^= mask as u8;
            } else {
                let i = at - m.len();
                let other = if s[i] == b'0' { b'1' } else { b'0' };
                s[i] = if mask % 2 == 0 {
                    other
                } else {
                    s[i] ^ mask as u8
                };
            }
            if s.to_ascii_lowercase() != signature {
                prop_assert!(
                    verify_with(&key, &m, &s).is_err(),
                    "accepted after changing byte {at}"
                );
            }
        })
        .check();
    }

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
