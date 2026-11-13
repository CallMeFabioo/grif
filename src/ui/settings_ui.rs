//! Hex-style settings window: sections with cards of rows (title, description,
//! control), `rune-kit` components and the OpenCode theme. Changes are applied and saved immediately.

use std::rc::Rc;
use std::sync::Arc;

use rune::{Cx, El, Shortcut, ShortcutError, Tx, el};
use rune_kit::{
    Button, ButtonVariant, ControlSize, SegmentedControl, ShortcutRecorder, ShortcutRecorderState,
    Switch,
};

use super::kit::{self, page, section, setting_row};

use crate::settings::Settings;

pub const SIZE: (f32, f32) = (620.0, 456.0);

pub const FPS: [u32; 4] = [10, 15, 20, 30];
pub const MAX_SECS: [u32; 4] = [30, 60, 120, 300];
const MAX_LABELS: [&str; 4] = ["30 s", "1 min", "2 min", "5 min"];

/// Registers the new shortcut before releasing the previous one; on error, keeps the previous one.
pub type Register = Rc<dyn Fn(Option<&Shortcut>) -> Result<(), ShortcutError>>;
/// Persists and applies settings (in the controller).
pub type Save = Arc<dyn Fn(Settings) + Send + Sync>;

pub struct SettingsUi {
    pub settings: Settings,
    pub recorder: ShortcutRecorderState,
    pub register: Register,
    pub save: Save,
    pub open_folder: Arc<dyn Fn(&std::path::Path) + Send + Sync>,
}

impl SettingsUi {
    pub fn new(settings: Settings, register: Register, save: Save) -> Self {
        let recorder = ShortcutRecorderState::new(settings.shortcut.parse().ok());
        Self {
            settings,
            recorder,
            register,
            save,
            open_folder: Arc::new(|_| {}),
        }
    }

    fn commit(&mut self) {
        (self.save)(self.settings.clone());
    }

    pub fn set_fps(&mut self, fps: u32) {
        self.settings.fps = fps;
        self.commit();
    }

    pub fn set_cursor(&mut self, on: bool) {
        self.settings.cursor = on;
        self.commit();
    }

    pub fn set_max(&mut self, secs: u32) {
        self.settings.max_duration_secs = secs;
        self.commit();
    }

    pub fn change_shortcut(&mut self, next: Option<&Shortcut>) -> Result<(), ShortcutError> {
        (self.register)(next)?;
        self.settings.shortcut = next.map(|s| s.to_string()).unwrap_or_default();
        self.commit();
        Ok(())
    }
}

/// Keeps the end of the path (which identifies the folder) and marks the cut with "…".
pub fn shorten(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max {
        return path.to_string();
    }
    let tail: String = path.chars().skip(n - (max - 1)).collect();
    format!("…{tail}")
}

pub fn view(s: &SettingsUi, cx: &mut Cx<SettingsUi>) -> El {
    let k = kit::kit(cx.system_dark());
    let recorder = ShortcutRecorder::new("shortcut", &s.recorder, |s: &mut SettingsUi| {
        &mut s.recorder
    })
    .label("Recording shortcut")
    .on_change(|s: &mut SettingsUi, next: Option<&Shortcut>, _: &mut Tx| s.change_shortcut(next))
    .build(k);

    let fps_labels = FPS.map(|v| v.to_string());
    let fps = SegmentedControl::new(&fps_labels, FPS.iter().position(|&v| v == s.settings.fps))
        .label("Frames per second")
        .width(Some(200.0))
        .on_pick(|s: &mut SettingsUi, i: usize, _: &mut Tx| s.set_fps(FPS[i]))
        .build(k);
    let max = SegmentedControl::new(
        &MAX_LABELS,
        MAX_SECS
            .iter()
            .position(|&v| v == s.settings.max_duration_secs),
    )
    .label("Maximum duration")
    .width(Some(232.0))
    .on_pick(|s: &mut SettingsUi, i: usize, _: &mut Tx| s.set_max(MAX_SECS[i]))
    .build(k);
    let cursor = Switch::new(s.settings.cursor)
        .label("Show cursor")
        .hide_label()
        .on_toggle(|s: &mut SettingsUi| s.set_cursor(!s.settings.cursor))
        .build(k);
    let open = Button::new("Open")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .on_press(|s: &mut SettingsUi| {
            let _ = std::fs::create_dir_all(&s.settings.output_dir);
            (s.open_folder)(&s.settings.output_dir)
        })
        .build(k);
    let folder = shorten(&s.settings.output_dir.display().to_string(), 48);

    page(k, "Settings")
        .child(section(
            k,
            "recording",
            "Recording",
            vec![
                setting_row(
                    k,
                    "row-shortcut",
                    "Shortcut",
                    Some("Opens the selector; stops recording and saves the GIF"),
                    recorder,
                ),
                setting_row(
                    k,
                    "row-fps",
                    "Frames per second",
                    Some("More frames: smoother motion, larger file"),
                    el().key("fps").child(fps),
                ),
                setting_row(
                    k,
                    "row-cursor",
                    "Show cursor",
                    None,
                    el().key("cursor").child(cursor),
                ),
                setting_row(
                    k,
                    "row-max",
                    "Maximum duration",
                    Some("Recording stops automatically at the limit"),
                    el().key("max").child(max),
                ),
            ],
        ))
        .child(section(
            k,
            "files",
            "Files",
            vec![setting_row(
                k,
                "row-output-folder",
                "GIF folder",
                Some(&folder),
                el().key("open-output-folder").child(open),
            )],
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::cell::RefCell;
    use std::sync::Mutex;

    type Setup = (
        Runtime<SettingsUi>,
        Arc<Mutex<Vec<Settings>>>,
        Rc<RefCell<Vec<String>>>,
    );

    fn setup(fail: bool) -> Setup {
        let saved = Arc::new(Mutex::new(Vec::new()));
        let registered = Rc::new(RefCell::new(Vec::new()));
        let (s2, r2) = (saved.clone(), registered.clone());
        let register: Register = Rc::new(move |next: Option<&Shortcut>| {
            if fail {
                return Err(ShortcutError::Conflict);
            }
            r2.borrow_mut()
                .push(next.map(|s| s.to_string()).unwrap_or_default());
            Ok(())
        });
        let ui = SettingsUi::new(
            Settings::default(),
            register,
            Arc::new(move |s| s2.lock().unwrap().push(s)),
        );
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(ui, view, SIZE, env);
        rt.frame(0.0);
        (rt, saved, registered)
    }

    fn press(rt: &mut Runtime<SettingsUi>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
    }

    #[test]
    fn long_path_is_shortened_from_the_beginning() {
        assert_eq!(shorten(r"C:\a", 40), r"C:\a");
        let long = r"C:\Users\someone\Projects\grif\proof\e2e\gifs";
        let s = shorten(long, 20);
        assert_eq!(s.chars().count(), 20);
        assert!(s.starts_with('…') && s.ends_with(r"e2e\gifs"));
    }

    #[test]
    fn choices_are_saved_immediately() {
        let (mut rt, saved, _) = setup(false);
        press(&mut rt, "fps/segment3");
        press(&mut rt, "cursor");
        press(&mut rt, "max/segment2");
        let last = saved.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (last.fps, last.cursor, last.max_duration_secs),
            (30, false, 120)
        );
        assert_eq!(saved.lock().unwrap().len(), 3);
    }

    #[test]
    fn changing_shortcut_registers_and_saves() {
        let (mut rt, saved, registered) = setup(false);
        let next: Shortcut = "ctrl+shift+f9".parse().unwrap();
        rt.state.change_shortcut(Some(&next)).unwrap();
        assert_eq!(*registered.borrow(), vec!["ctrl+shift+f9".to_string()]);
        assert_eq!(saved.lock().unwrap()[0].shortcut, "ctrl+shift+f9");
    }

    #[test]
    fn conflict_keeps_the_previous_shortcut() {
        let (mut rt, saved, _) = setup(true);
        let next: Shortcut = "ctrl+shift+f9".parse().unwrap();
        assert_eq!(
            rt.state.change_shortcut(Some(&next)),
            Err(ShortcutError::Conflict)
        );
        assert_eq!(rt.state.settings.shortcut, "ctrl+alt+g");
        assert!(saved.lock().unwrap().is_empty());
    }
}
