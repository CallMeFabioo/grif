//! About window: icon, version, shortcut, paths, update status and the version details to paste
//! into a bug report. The controller supplies the update actions; this module only draws them.

use std::path::PathBuf;
use std::sync::Arc;

use rune::{ClipboardContent, Cx, El, Key, KeyEvent, Pixels, TextStyle, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::kit::{self, DESCRIPTION, ROW_PX};
use super::preview::human_bytes;
use super::settings_ui::shorten;
use crate::settings::Settings;
use crate::update::{self, Release, Stage};
use crate::version;

pub const SIZE: (f32, f32) = (480.0, 490.0);

/// What the Updates line says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading { done: u64, total: u64 },
    Verifying,
    Installing,
    Updated { label: String, notes: String },
    Failed(String),
    Unavailable(String),
}

pub struct About {
    icon: Pixels,
    pub version: String,
    pub shortcut: String,
    pub config: String,
    pub output: String,
    pub copied: bool,
    pub update: Option<Release>,
    pub status: Status,
    check: Option<Arc<dyn Fn() + Send + Sync>>,
    install: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl About {
    pub fn new(settings: &Settings, config: PathBuf) -> Self {
        let icon = Pixels::new();
        let (size, rgba) = crate::icon::app_icon(64);
        icon.set(size, size, rgba);
        let status = if let Some(reason) = update::unavailable() {
            Status::Unavailable(reason.into())
        } else if update::source(settings).is_none() {
            Status::Unavailable("No update source is configured.".into())
        } else {
            Status::Idle
        };
        let mut about = Self {
            icon,
            version: version::label(),
            shortcut: String::new(),
            config: shorten(&config.display().to_string(), 48),
            output: String::new(),
            copied: false,
            update: None,
            status,
            check: None,
            install: None,
        };
        about.set_settings(settings);
        about
    }

    /// The controller's actions for the two update buttons.
    pub fn with_actions(
        mut self,
        check: Arc<dyn Fn() + Send + Sync>,
        install: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        self.check = Some(check);
        self.install = Some(install);
        self
    }

    /// The shortcut and output folder after a settings change.
    pub fn set_settings(&mut self, settings: &Settings) {
        self.shortcut = pretty_shortcut(&settings.shortcut);
        self.output = shorten(&settings.output_dir.display().to_string(), 48);
        self.copied = false;
    }

    /// The feed has a newer build.
    pub fn set_update(&mut self, release: Release) {
        self.update = Some(release);
        self.status = Status::Available;
    }

    pub fn set_status(&mut self, status: Status) {
        self.status = status;
    }

    /// How the install in progress is going.
    pub fn set_stage(&mut self, stage: Stage) {
        self.status = match stage {
            Stage::Downloading { done, total } => Status::Downloading { done, total },
            Stage::Verifying => Status::Verifying,
            Stage::Installing => Status::Installing,
        };
    }

    /// What the copy the installer started learned about the update.
    pub fn set_outcome(&mut self, outcome: update::Outcome) {
        match outcome {
            update::Outcome::Done { label, notes } => {
                self.update = None;
                self.status = Status::Updated { label, notes };
            }
            update::Outcome::Failed { label, log } => {
                self.status = Status::Failed(format!("Update to {label} failed; see {log}"));
            }
        }
    }

    pub fn status_text(&self) -> String {
        match &self.status {
            Status::Idle => "Not checked yet".into(),
            Status::Checking => "Checking…".into(),
            Status::UpToDate => "Up to date".into(),
            Status::Available => self
                .update
                .as_ref()
                .map(|release| {
                    if release.notes.is_empty() {
                        format!("{} available", release.label())
                    } else {
                        format!("{} available · {}", release.label(), release.notes)
                    }
                })
                .unwrap_or_else(|| "Update available".into()),
            Status::Downloading { done, total } => {
                if *total == 0 {
                    "Downloading…".into()
                } else {
                    format!(
                        "Downloading {} of {}",
                        human_bytes(*done),
                        human_bytes(*total)
                    )
                }
            }
            Status::Verifying => "Verifying the installer…".into(),
            Status::Installing => "Installing; Grif reopens in a moment.".into(),
            Status::Updated { label, notes } => {
                if notes.is_empty() {
                    format!("Updated to {label}")
                } else {
                    format!("Updated to {label} · {notes}")
                }
            }
            Status::Failed(message) => message.clone(),
            Status::Unavailable(reason) => reason.clone(),
        }
    }

    /// A check or an install is running.
    pub fn busy(&self) -> bool {
        matches!(
            self.status,
            Status::Checking | Status::Downloading { .. } | Status::Verifying | Status::Installing
        )
    }

    fn can_check(&self) -> bool {
        !self.busy() && !matches!(self.status, Status::Unavailable(_))
    }

    fn can_install(&self) -> bool {
        self.update.is_some() && !self.busy() && !matches!(self.status, Status::Updated { .. })
    }

    /// What the copy button writes: what a bug report needs.
    pub fn details(&self) -> String {
        format!(
            "{}\nShortcut: {}\nConfiguration: {}\nGIF folder: {}\nUpdates: {}",
            version::details(),
            self.shortcut,
            self.config,
            self.output,
            self.status_text()
        )
    }
}

/// `ctrl+alt+g` as `Ctrl+Alt+G`; text that isn't a shortcut comes back unchanged.
fn pretty_shortcut(shortcut: &str) -> String {
    shortcut
        .parse::<rune::Shortcut>()
        .map(|shortcut| shortcut.keycaps().join("+"))
        .unwrap_or_else(|_| shortcut.to_string())
}

pub fn on_key(_: &mut About, event: &KeyEvent, tx: &mut Tx) -> bool {
    match event.key {
        Key::Escape | Key::Enter => {
            tx.close_window();
            true
        }
        _ => false,
    }
}

fn action(key: &'static str, button: El) -> El {
    el().key(key).child(button)
}

/// A compact label/value line for the About card.
fn line(k: &Kit, key: &str, label: &str, value: String) -> El {
    row()
        .key(key)
        .min_h(44.0)
        .px(ROW_PX)
        .py(6.0)
        .gap(16.0)
        .center_y()
        .child(
            text(label.to_string())
                .w(150.0)
                .font(k.ty.ui)
                .color(k.c.text_muted),
        )
        .child(
            text(value)
                .grow(1.0)
                .truncate_middle()
                .font(k.ty.ui)
                .color(k.c.text_base),
        )
}

pub fn view(s: &About, cx: &mut Cx<About>) -> El {
    let k = kit::kit(cx.system_dark());
    let copy = Button::new(if s.copied { "Copied" } else { "Copy version" })
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .on_press_tx(|s: &mut About, tx: &mut Tx| {
            tx.copy_rich(ClipboardContent::new(s.details()));
            s.copied = true;
        })
        .build(k);
    let check = Button::new("Check now")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .disabled(!s.can_check())
        .on_press(|s: &mut About| {
            if let Some(check) = &s.check {
                check();
            }
        })
        .build(k);
    let install = s.update.as_ref().map(|release| {
        Button::new(format!("Install {}", release.label()))
            .variant(ButtonVariant::Contrast)
            .control_size(ControlSize::Regular)
            .disabled(!s.can_install())
            .on_press(|s: &mut About| {
                if let Some(install) = &s.install {
                    install();
                }
            })
            .build(k)
    });
    let close = Button::new("Close")
        .variant(ButtonVariant::Ghost)
        .on_press_tx(|_: &mut About, tx: &mut Tx| tx.close_window())
        .build(k);

    let mut actions = row()
        .key("actions")
        .gap(8.0)
        .center_y()
        .mx(ROW_PX)
        .child(action("check", check));
    if let Some(install) = install {
        actions = actions.child(action("install", install));
    }
    actions = actions
        .child(action("copy", copy))
        .child(el().grow(1.0))
        .child(action("close", close));

    kit::page(k, "About Grif")
        .child(
            row()
                .key("header")
                .gap(16.0)
                .center_y()
                .mx(ROW_PX)
                .child(el().size(56.0, 56.0).radius(13.0).pixels(&s.icon))
                .child(
                    col()
                        .gap(2.0)
                        .child(
                            text("Grif")
                                .font(TextStyle::new(24.0, 600.0).lh(28.0))
                                .color(k.c.text_base),
                        )
                        .child(
                            text(format!("Version {}", s.version))
                                .key("version")
                                .font(k.ty.ui)
                                .color(k.c.text_muted),
                        ),
                ),
        )
        .child(kit::section(
            k,
            "application",
            "Application",
            vec![
                line(k, "shortcut", "Recording shortcut", s.shortcut.clone()),
                line(k, "config", "Configuration file", s.config.clone()),
                line(k, "output", "GIF folder", s.output.clone()),
                line(k, "updates", "Updates", s.status_text()),
            ],
        ))
        .child(el().grow(1.0))
        .child(
            el()
                .w_full()
                .px(ROW_PX)
                .child(
                    text(
                        "Grif is MIT-licensed. It uses Rune (MIT) and the Inter and IBM Plex Mono fonts (OFL).",
                    )
                    .key("license")
                    .wrap()
                    .w_full()
                    .font(DESCRIPTION)
                    .color(k.c.text_muted),
                ),
        )
        .child(actions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn setup() -> (Runtime<About>, rune::clipboard::MemoryClipboard) {
        let ui = About::new(
            &Settings::default(),
            PathBuf::from(r"C:\Users\you\AppData\Roaming\Grif\config.json"),
        );
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let clipboard = rune::clipboard::memory();
        let mut rt = Runtime::new(ui, view, SIZE, env);
        rt.use_clipboard(&clipboard);
        rt.frame(0.0);
        (rt, clipboard)
    }

    fn release() -> Release {
        Release {
            version: "0.1.1".parse().unwrap(),
            installer: "Grif-0.1.1-windows-x64-setup.exe".into(),
            size: 9_646_184,
            sha256: "0".repeat(64),
            notes: "App icon".into(),
        }
    }

    #[test]
    fn it_shows_the_version_shortcut_paths_updates_and_actions() {
        let (rt, _) = setup();
        for key in [
            "version", "shortcut", "config", "output", "updates", "license", "check", "copy",
            "close",
        ] {
            assert!(rt.presented(key).is_some(), "no {key}");
        }
        let rect = |key: &str| {
            rt.presented(key)
                .map(|(rect, _)| rect)
                .unwrap_or_else(|| panic!("no {key}"))
        };
        for key in ["check", "copy", "close"] {
            let [x, y, w, h] = rect(key);
            assert!(
                x >= 0.0 && y >= 0.0 && x + w <= SIZE.0 && y + h <= SIZE.1,
                "{key} runs outside the window: {:?}",
                rect(key)
            );
        }
        let (card, license, copy) = (rect("application"), rect("license"), rect("copy"));
        let shortcut = rect("shortcut");
        assert_eq!(
            license[0],
            shortcut[0] + ROW_PX,
            "the license starts at the card's text column"
        );
        assert_eq!(
            license[0] + license[2],
            shortcut[0] + shortcut[2] - ROW_PX,
            "the license ends at the card's text column"
        );
        assert!(
            card[1] + card[3] <= license[1],
            "the card runs into the license"
        );
        assert!(
            license[1] + license[3] <= copy[1],
            "the license runs into the buttons"
        );
    }

    #[test]
    fn copying_writes_the_version_details() {
        let (mut rt, clipboard) = setup();
        let (x, y) = rt.find("copy").expect("copy button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        let text = clipboard.text().expect("copied text").to_string();
        assert!(text.starts_with("Grif "), "{text}");
        assert!(text.contains("Shortcut: Ctrl+Alt+G"), "{text}");
        assert!(text.contains("Configuration: "), "{text}");
        assert!(text.contains("GIF folder: "), "{text}");
        assert!(text.contains("Updates: "), "{text}");
        assert!(rt.state.copied);
    }

    #[test]
    fn an_offer_shows_its_version_and_runs_the_actions() {
        let checked = Arc::new(AtomicUsize::new(0));
        let installed = Arc::new(AtomicUsize::new(0));
        let (c, i) = (checked.clone(), installed.clone());
        let ui = About::new(
            &Settings::default(),
            PathBuf::from(r"C:\Users\you\AppData\Roaming\Grif\config.json"),
        )
        .with_actions(
            Arc::new(move || {
                c.fetch_add(1, Ordering::SeqCst);
            }),
            Arc::new(move || {
                i.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let mut state = ui;
        state.set_update(release());
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(state, view, SIZE, env);
        rt.frame(0.0);
        assert!(rt.state.status_text().contains("0.1.1"));
        assert!(rt.state.status_text().contains("App icon"));
        assert!(rt.presented("install").is_some());

        for key in ["check", "install"] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.1);
        }
        assert_eq!(checked.load(Ordering::SeqCst), 1);
        assert_eq!(installed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_status_follows_the_install_steps() {
        let mut about = About::new(
            &Settings::default(),
            PathBuf::from(r"C:\Users\you\AppData\Roaming\Grif\config.json"),
        );
        about.set_stage(Stage::Downloading {
            done: 4_404_019,
            total: 9_646_184,
        });
        assert!(about.status_text().contains("Downloading"));
        assert!(about.busy());
        about.set_stage(Stage::Verifying);
        assert_eq!(about.status_text(), "Verifying the installer…");
        about.set_stage(Stage::Installing);
        assert_eq!(about.status_text(), "Installing; Grif reopens in a moment.");
        about.set_outcome(update::Outcome::Done {
            label: "0.1.1".into(),
            notes: "App icon".into(),
        });
        assert_eq!(about.status_text(), "Updated to 0.1.1 · App icon");
        assert!(!about.busy());
    }

    #[test]
    fn the_shortcut_reads_as_keycaps() {
        assert_eq!(pretty_shortcut("ctrl+alt+g"), "Ctrl+Alt+G");
        assert_eq!(pretty_shortcut("not a shortcut"), "not a shortcut");
    }
}
