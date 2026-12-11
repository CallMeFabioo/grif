//! Hex-style settings window: sections with cards of rows (title, description,
//! control), `rune-kit` components and the OpenCode theme. Changes are applied and saved immediately.
//!
//! The GIF folder is chosen with Rune's native folder dialog (`Tx::open_folder`), which runs
//! beside the window without blocking it. Start with Windows goes through [`Autostart`], so
//! headless tests never touch the registry.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use rune::{Cx, El, FileDialogOptions, FileDialogResult, Shortcut, ShortcutError, Tx, el, row};
use rune_kit::{
    Button, ButtonVariant, ControlSize, SegmentedControl, ShortcutRecorder, ShortcutRecorderState,
    Switch,
};

use super::kit::{self, page, section, setting_row};

use crate::settings::Settings;

pub const SIZE: (f32, f32) = (620.0, 640.0);

pub const FPS: [u32; 4] = [10, 15, 20, 30];
pub const MAX_SECS: [u32; 4] = [30, 60, 120, 300];
const MAX_LABELS: [&str; 4] = ["30 s", "1 min", "2 min", "5 min"];

/// Registers the new shortcut before releasing the previous one; on error, keeps the previous one.
pub type Register = Rc<dyn Fn(Option<&Shortcut>) -> Result<(), ShortcutError>>;
/// Persists and applies settings (in the controller).
pub type Save = Arc<dyn Fn(Settings) + Send + Sync>;

/// Starting Grif when the user signs in to Windows. The app writes the same `Run` value the
/// installer's task does (`platform::RunAtSignIn`); tests inject a fake.
pub trait Autostart {
    fn enabled(&self) -> bool;
    fn set(&self, on: bool) -> Result<(), String>;
}

/// No platform behind it (snapshots and tests that don't care): off, and it can't be turned on.
struct NoAutostart;

impl Autostart for NoAutostart {
    fn enabled(&self) -> bool {
        false
    }

    fn set(&self, _: bool) -> Result<(), String> {
        Err("Start with Windows is not available here.".into())
    }
}

pub struct SettingsUi {
    pub settings: Settings,
    pub recorder: ShortcutRecorderState,
    pub register: Register,
    pub save: Save,
    pub open_folder: Arc<dyn Fn(&std::path::Path) + Send + Sync>,
    pub autostart: Rc<dyn Autostart>,
    /// What the Start with Windows switch shows: the `Run` value as last read or written.
    pub start_with_windows: bool,
    /// Why the folder picker could not open, shown under the GIF folder.
    pub folder_error: Option<String>,
    /// Why Start with Windows could not change, shown under it.
    pub autostart_error: Option<String>,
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
            autostart: Rc::new(NoAutostart),
            start_with_windows: false,
            folder_error: None,
            autostart_error: None,
        }
    }

    /// Backs the Start with Windows switch with `autostart`, reading its current state.
    pub fn with_autostart(mut self, autostart: Rc<dyn Autostart>) -> Self {
        self.start_with_windows = autostart.enabled();
        self.autostart = autostart;
        self
    }

    fn commit(&mut self) {
        (self.save)(self.settings.clone());
    }

    pub fn set_start_with_windows(&mut self, on: bool) {
        match self.autostart.set(on) {
            Ok(()) => {
                self.start_with_windows = on;
                self.autostart_error = None;
            }
            Err(e) => self.autostart_error = Some(e),
        }
    }

    /// Asks for the GIF folder with the native folder dialog, starting at the current one.
    /// The answer arrives on a later frame; the window keeps running meanwhile.
    pub fn choose_folder(&mut self, tx: &mut Tx) {
        let current = &self.settings.output_dir;
        let options = FileDialogOptions {
            title: "Choose the folder for GIFs".into(),
            directory: current.is_dir().then(|| current.clone()),
            ..Default::default()
        };
        tx.open_folder(options, |s: &mut SettingsUi, result, _: &mut Tx| {
            s.folder_chosen(result)
        });
    }

    /// The folder dialog's answer: a folder is saved at once, cancelling changes nothing.
    pub fn folder_chosen(&mut self, result: FileDialogResult) {
        match result {
            Ok(Some(dir)) => {
                self.folder_error = None;
                self.set_output_dir(dir);
            }
            Ok(None) => {}
            Err(e) => self.folder_error = Some(format!("Could not choose a folder: {e}")),
        }
    }

    pub fn set_output_dir(&mut self, dir: PathBuf) {
        if dir.as_os_str().is_empty() || dir == self.settings.output_dir {
            return;
        }
        self.settings.output_dir = dir;
        self.commit();
    }

    pub fn set_fps(&mut self, fps: u32) {
        self.settings.fps = fps;
        self.commit();
    }

    pub fn set_cursor(&mut self, on: bool) {
        self.settings.cursor = on;
        self.commit();
    }

    pub fn set_check_for_updates(&mut self, on: bool) {
        self.settings.check_for_updates = on;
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
    let change = Button::new("Change…")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .on_press_tx(|s: &mut SettingsUi, tx: &mut Tx| s.choose_folder(tx))
        .build(k);
    let open = Button::new("Open")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .on_press(|s: &mut SettingsUi| {
            let _ = std::fs::create_dir_all(&s.settings.output_dir);
            (s.open_folder)(&s.settings.output_dir)
        })
        .build(k);
    let folder = s
        .folder_error
        .clone()
        .unwrap_or_else(|| shorten(&s.settings.output_dir.display().to_string(), 44));
    let autostart = Switch::new(s.start_with_windows)
        .label("Start with Windows")
        .hide_label()
        .on_toggle(|s: &mut SettingsUi| s.set_start_with_windows(!s.start_with_windows))
        .build(k);
    let updates = Switch::new(s.settings.check_for_updates)
        .label("Check for updates")
        .hide_label()
        .on_toggle(|s: &mut SettingsUi| s.set_check_for_updates(!s.settings.check_for_updates))
        .build(k);
    let autostart_note = s
        .autostart_error
        .as_deref()
        .unwrap_or("Grif waits in the tray after you sign in");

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
                row()
                    .gap(8.0)
                    .center_y()
                    .child(el().key("change-output-folder").child(change))
                    .child(el().key("open-output-folder").child(open)),
            )],
        ))
        .child(section(
            k,
            "system",
            "System",
            vec![
                setting_row(
                    k,
                    "row-autostart",
                    "Start with Windows",
                    Some(autostart_note),
                    el().key("autostart").child(autostart),
                ),
                setting_row(
                    k,
                    "row-updates",
                    "Check for updates",
                    Some("Asks GitHub for a newer release every few hours"),
                    el().key("updates").child(updates),
                ),
            ],
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, FileDialogError, FileDialogKind, Runtime};
    use std::cell::{Cell, RefCell};
    use std::sync::Mutex;

    /// The registry's `Run` value, in memory.
    #[derive(Default)]
    struct FakeAutostart {
        on: Cell<bool>,
        fail: bool,
        writes: RefCell<Vec<bool>>,
    }

    impl Autostart for FakeAutostart {
        fn enabled(&self) -> bool {
            self.on.get()
        }

        fn set(&self, on: bool) -> Result<(), String> {
            if self.fail {
                return Err("access denied".into());
            }
            self.writes.borrow_mut().push(on);
            self.on.set(on);
            Ok(())
        }
    }

    type Setup = (
        Runtime<SettingsUi>,
        Arc<Mutex<Vec<Settings>>>,
        Rc<RefCell<Vec<String>>>,
    );

    fn setup(fail: bool) -> Setup {
        setup_with(fail, None)
    }

    fn setup_with(fail: bool, autostart: Option<Rc<FakeAutostart>>) -> Setup {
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
        let mut ui = SettingsUi::new(
            Settings::default(),
            register,
            Arc::new(move |s| s2.lock().unwrap().push(s)),
        );
        if let Some(autostart) = autostart {
            ui = ui.with_autostart(autostart);
        }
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
    fn every_row_fits_in_the_window() {
        let (rt, _, _) = setup(false);
        for key in [
            "row-shortcut",
            "row-fps",
            "row-cursor",
            "row-max",
            "row-output-folder",
            "change-output-folder",
            "open-output-folder",
            "row-autostart",
            "autostart",
            "row-updates",
            "updates",
        ] {
            let ([x, y, w, h], _) = rt.presented(key).unwrap_or_else(|| panic!("no {key}"));
            assert!(
                x >= 0.0 && y >= 0.0 && x + w <= SIZE.0 && y + h <= SIZE.1,
                "{key} runs outside the window: {:?}",
                [x, y, w, h]
            );
        }
    }

    #[test]
    fn changing_the_folder_asks_for_a_folder_and_saves_it() {
        let (mut rt, saved, _) = setup(false);
        press(&mut rt, "change-output-folder");
        let (kind, options) = rt.file_dialog().expect("a folder dialog");
        assert_eq!(kind, FileDialogKind::Folder);
        assert!(!options.title.is_empty());
        let chosen = PathBuf::from(r"D:\Clips\Grif");
        rt.resolve_file_dialog(Some(chosen.clone())).unwrap();
        rt.frame(0.2);
        assert_eq!(rt.state.settings.output_dir, chosen);
        assert_eq!(saved.lock().unwrap().len(), 1);
        assert_eq!(saved.lock().unwrap()[0].output_dir, chosen);

        // Cancelling, or choosing the same folder, saves nothing.
        press(&mut rt, "change-output-folder");
        rt.resolve_file_dialog(None).unwrap();
        rt.frame(0.3);
        press(&mut rt, "change-output-folder");
        rt.resolve_file_dialog(Some(chosen.clone())).unwrap();
        rt.frame(0.4);
        assert_eq!(saved.lock().unwrap().len(), 1);
        assert_eq!(rt.state.settings.output_dir, chosen);
    }

    #[test]
    fn a_folder_dialog_that_fails_says_why_and_keeps_the_folder() {
        let (mut rt, saved, _) = setup(false);
        let before = rt.state.settings.output_dir.clone();
        rt.state
            .folder_chosen(Err(FileDialogError("no dialog".into())));
        rt.frame(0.1);
        assert!(
            rt.state
                .folder_error
                .as_deref()
                .unwrap()
                .contains("no dialog")
        );
        assert_eq!(rt.state.settings.output_dir, before);
        assert!(saved.lock().unwrap().is_empty());
    }

    #[test]
    fn start_with_windows_reads_and_writes_the_injected_setting() {
        let fake = Rc::new(FakeAutostart::default());
        fake.on.set(true);
        let (mut rt, saved, _) = setup_with(false, Some(fake.clone()));
        assert!(
            rt.state.start_with_windows,
            "it starts from the current value"
        );
        press(&mut rt, "autostart");
        assert!(!rt.state.start_with_windows);
        press(&mut rt, "autostart");
        assert!(rt.state.start_with_windows);
        assert_eq!(*fake.writes.borrow(), vec![false, true]);
        assert!(
            saved.lock().unwrap().is_empty(),
            "not a config.json setting"
        );
    }

    #[test]
    fn start_with_windows_that_cannot_change_stays_and_says_why() {
        let fake = Rc::new(FakeAutostart {
            fail: true,
            ..Default::default()
        });
        let (mut rt, _, _) = setup_with(false, Some(fake));
        press(&mut rt, "autostart");
        assert!(!rt.state.start_with_windows);
        assert_eq!(rt.state.autostart_error.as_deref(), Some("access denied"));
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
    fn checking_for_updates_can_be_turned_off_and_on() {
        let (mut rt, saved, _) = setup(false);
        assert!(rt.state.settings.check_for_updates, "on by default");
        press(&mut rt, "updates");
        assert!(!saved.lock().unwrap().last().unwrap().check_for_updates);
        press(&mut rt, "updates");
        assert!(saved.lock().unwrap().last().unwrap().check_for_updates);
        assert_eq!(saved.lock().unwrap().len(), 2);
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
