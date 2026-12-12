//! User settings, stored as local JSON (`%APPDATA%\Grif\config.json`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// What to do after a recording is safely on disk. Manual preview and export
/// actions never replace the clipboard automatically.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterSave {
    #[default]
    Preview,
    CopyAndPreview,
    CopyOnly,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Global shortcut in Rune format, for example `ctrl+alt+g`.
    pub shortcut: String,
    pub fps: u32,
    pub cursor: bool,
    pub after_save: AfterSave,
    pub output_dir: PathBuf,
    pub max_duration_secs: u32,
    pub max_width: u32,
    pub max_height: u32,
    /// Check the update feed while the installed app runs.
    pub check_for_updates: bool,
    /// Folder holding `latest.json`; empty uses the feed baked in at build time.
    pub update_source: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: "ctrl+alt+g".into(),
            fps: 15,
            cursor: true,
            after_save: AfterSave::Preview,
            output_dir: default_output_dir(),
            max_duration_secs: 60,
            max_width: 1920,
            max_height: 1200,
            check_for_updates: true,
            update_source: None,
        }
    }
}

impl Settings {
    /// Out-of-range values revert to defaults.
    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        if !(1..=50).contains(&self.fps) {
            self.fps = d.fps;
        }
        if !(1..=600).contains(&self.max_duration_secs) {
            self.max_duration_secs = d.max_duration_secs;
        }
        if !(16..=7680).contains(&self.max_width) {
            self.max_width = d.max_width;
        }
        if !(16..=4320).contains(&self.max_height) {
            self.max_height = d.max_height;
        }
        if self.shortcut.trim().is_empty() {
            self.shortcut = d.shortcut;
        }
        if self.output_dir.as_os_str().is_empty() {
            self.output_dir = d.output_dir;
        }
        if self
            .update_source
            .as_ref()
            .is_some_and(|source| source.as_os_str().is_empty())
        {
            self.update_source = None;
        }
        self
    }

    /// Reads the file; if it does not exist, creates it with defaults. A read error returns
    /// defaults and the message, without overwriting the user's file.
    pub fn load_or_create(path: &Path) -> (Self, Option<String>) {
        let loaded = Self::load(path);
        (loaded.settings, loaded.error)
    }

    /// [`Settings::load_or_create`], also saying whether the file was missing: a first run.
    pub fn load(path: &Path) -> Loaded {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Self>(&text) {
                Ok(s) => Loaded::existing(s.sanitized(), None),
                Err(e) => Loaded::existing(
                    Self::default(),
                    Some(format!("invalid configuration in {}: {e}", path.display())),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let settings = Self::default();
                let error = settings.save(path).err();
                Loaded {
                    settings,
                    error,
                    created: true,
                }
            }
            Err(e) => Loaded::existing(
                Self::default(),
                Some(format!("could not read {}: {e}", path.display())),
            ),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let err = |e: &dyn std::fmt::Display| format!("could not save {}: {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| err(&e))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| err(&e))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| err(&e))?;
        std::fs::rename(&tmp, path).map_err(|e| err(&e))
    }
}

/// What [`Settings::load`] found.
#[derive(Debug)]
pub struct Loaded {
    pub settings: Settings,
    /// Why the file could not be read or written; the settings are then the defaults.
    pub error: Option<String>,
    /// The file did not exist: this is the first run with this configuration.
    pub created: bool,
}

impl Loaded {
    fn existing(settings: Settings, error: Option<String>) -> Self {
        Self {
            settings,
            error,
            created: false,
        }
    }
}

/// `%USERPROFILE%\Videos\Grif`.
pub fn default_output_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("Videos").join("Grif")
}

/// `%APPDATA%\Grif\config.json`, or `GRIF_CONFIG` (used by end-to-end tests).
pub fn config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("GRIF_CONFIG") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Grif").join("config.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("grif-cfg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("config.json")
    }

    #[test]
    fn creates_defaults_and_reads_them_back() {
        let p = tmp("round-trip");
        let (s, err) = Settings::load_or_create(&p);
        assert!(err.is_none());
        assert!(p.exists());
        let mut changed = s.clone();
        changed.fps = 10;
        changed.after_save = AfterSave::CopyOnly;
        changed.shortcut = "ctrl+shift+f9".into();
        changed.output_dir = p.parent().unwrap().join("gifs");
        changed.max_duration_secs = 120;
        changed.max_width = 1280;
        changed.max_height = 720;
        changed.save(&p).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "shortcut": "ctrl+shift+f9",
                "fps": 10,
                "cursor": true,
                "after_save": "copy_only",
                "output_dir": changed.output_dir,
                "max_duration_secs": 120,
                "max_width": 1280,
                "max_height": 720,
                "check_for_updates": true,
                "update_source": null
            })
        );
        assert_eq!(Settings::load_or_create(&p).0, changed);
    }

    #[test]
    fn only_a_missing_file_is_a_first_run() {
        let p = tmp("first-run");
        let first = Settings::load(&p);
        assert!(first.created && first.error.is_none());
        let again = Settings::load(&p);
        assert!(!again.created && again.error.is_none());
        std::fs::write(&p, "{ this is not json").unwrap();
        let broken = Settings::load(&p);
        assert!(!broken.created && broken.error.is_some());
    }

    #[test]
    fn missing_or_invalid_fields_use_defaults() {
        let p = tmp("partial");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, r#"{"fps": 999, "cursor": false}"#).unwrap();
        let (s, err) = Settings::load_or_create(&p);
        assert!(err.is_none());
        assert_eq!(s.fps, 15);
        assert!(!s.cursor);
        assert_eq!(s.shortcut, "ctrl+alt+g");
    }

    #[test]
    fn corrupted_json_is_not_overwritten() {
        let p = tmp("corrupted");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{ this is not json").unwrap();
        let (s, err) = Settings::load_or_create(&p);
        assert!(err.is_some());
        assert_eq!(s, Settings::default());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ this is not json");
    }
}
