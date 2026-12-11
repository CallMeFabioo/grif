//! Controller: owns the session. Receives events (shortcut, tray, selector, indicator, capture),
//! runs them through the state machine, and executes the effects.
//!
//! Runs on the UI thread; anything blocking (start/stop capture, finalize the GIF)
//! goes to dedicated threads, which respond via `AppHandle::update` carrying the `SessionId`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::{
    Align, App, AppHandle, AppSpec, DisplayTarget, NativeDisplayId, OverlayInput, OverlayOptions,
    OverlayPlacement, OverlaySpec, ScreenEdge, Shortcut, ShortcutError, ShortcutId, Tray,
    TrayEvent, TrayIcon, TrayItem, TraySpec, WindowOptions, WindowSpec, el,
};

use crate::capture::{CaptureOptions, Recording, local_stamp, monitor_at, monitor_geometry};
use crate::session::{Effect, Event, Phase, Session, SessionId, Target};
use crate::settings::{Settings, config_path};
use crate::ui::about::{self, About, Status};
use crate::ui::indicator::{self, Indicator};
use crate::ui::kit;
use crate::ui::preview;
use crate::ui::result::{self, Outcome, PreviewState, ResultUi, ShellAction};
use crate::ui::selector::{self, Selector, Sink};
use crate::ui::settings_ui::{self, SettingsUi};
use crate::update::{self, Release};

/// Waits after hiding the selector before capturing, so the compositor removes it from the screen.
const HIDE_GRACE: Duration = Duration::from_millis(150);

/// The link the installer opens with `grif.exe` before replacing the files: the resident copy
/// closes as if from the tray, dropping any recording and its temporary file.
pub const QUIT_LINK: &str = "grif://quit";

pub struct Ctl {
    session: Session,
    settings: Settings,
    recording: Option<(SessionId, Recording)>,
    unique: u64,
    me: AppHandle<Ctl>,
    selector: AppHandle<Selector>,
    indicator: IndicatorOps,
    result: AppHandle<ResultUi>,
    /// Preview frames (written by the preview thread, drawn by the result window).
    preview: rune::Pixels,
    /// Stops the current preview thread.
    preview_stop: Option<Arc<AtomicBool>>,
    settings_window: AppHandle<SettingsUi>,
    about_window: AppHandle<About>,
    hotkey: Hotkey,
    /// Global Esc, registered only while the indicator is on screen.
    escape: Option<ShortcutId>,
    /// The newer build the feed offers, with the folder it came from.
    update: Option<AvailableUpdate>,
    installing_update: bool,
    tray: Option<Tray>,
}

#[derive(Clone)]
struct AvailableUpdate {
    source: PathBuf,
    release: Release,
}

/// Runtime registration of the global shortcut, shared with the settings window.
/// Registers the new one before releasing the previous: on conflict, the previous stays in effect.
#[derive(Clone)]
struct Hotkey {
    me: AppHandle<Ctl>,
    current: Arc<Mutex<Option<ShortcutId>>>,
}

impl Hotkey {
    fn set(&self, next: Option<&Shortcut>) -> Result<(), ShortcutError> {
        let new = next
            .map(|sc| {
                self.me
                    .register_shortcut(sc.clone(), |c: &mut Ctl, _| c.dispatch(Event::Hotkey))
            })
            .transpose()?;
        let mut current = self.current.lock().map_err(|_| ShortcutError::NotRunning)?;
        if let Some(old) = *current
            && let Err(e) = self.me.unregister_shortcut(old)
        {
            if let Some(new) = new {
                let _ = self.me.unregister_shortcut(new);
            }
            return Err(e);
        }
        *current = new;
        Ok(())
    }
}

/// Operations on the indicator overlay. Rune does not re-export `OverlayHandle`,
/// so the type is captured in these closures.
struct IndicatorOps {
    show: Box<dyn Fn(SessionId, isize, indicator::Layout)>,
    hide: Box<dyn Fn()>,
}

/// Events sent to the controller from other threads.
fn sink_for(me: &AppHandle<Ctl>) -> Sink {
    let me = me.clone();
    Arc::new(move |e: Event| me.update(move |c: &mut Ctl, _| c.dispatch(e)))
}

impl Ctl {
    pub fn dispatch(&mut self, event: Event) {
        let trace = std::env::var_os("GRIF_TRACE").is_some();
        if trace {
            eprintln!("TRACE event {event:?} in {:?}", self.session.phase);
        }
        let effects = self.session.step(event);
        if trace {
            eprintln!("TRACE -> {:?} effects {effects:?}", self.session.phase);
        }
        for effect in effects {
            self.apply(effect);
        }
    }

    fn capture_ready(&mut self, id: SessionId, rec: Result<Recording, String>) {
        match rec {
            Ok(rec) => {
                self.recording = Some((id, rec));
                // Duration limit: a late stop event from another session is ignored.
                let me = self.me.clone();
                let max = Duration::from_secs(u64::from(self.settings.max_duration_secs));
                std::thread::spawn(move || {
                    std::thread::sleep(max);
                    me.update(move |c: &mut Ctl, _| c.dispatch(Event::StopRequested { id }));
                });
                self.dispatch(Event::CaptureStarted { id });
            }
            Err(message) => self.dispatch(Event::CaptureFailed { id, message }),
        }
    }

    fn take_recording(&mut self, id: SessionId) -> Option<Recording> {
        match self.recording.take() {
            Some((rid, rec)) if rid == id => Some(rec),
            other => {
                self.recording = other;
                None
            }
        }
    }

    fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::OpenSelector { id } => self.open_selector(id),
            Effect::CloseSelector => self.selector.hide(),
            Effect::StartCapture { id, target } => self.start_capture(id, target),
            Effect::ShowIndicator { id, target } => {
                (self.indicator.show)(id, target.hmonitor, indicator::layout(&target));
                self.arm_escape(id);
            }
            Effect::HideIndicator => {
                (self.indicator.hide)();
                self.disarm_escape();
            }
            Effect::StopCapture { id } => {
                let Some(rec) = self.take_recording(id) else {
                    self.dispatch(Event::FinishFailed {
                        id,
                        message: "recording was not active".into(),
                    });
                    return;
                };
                let me = self.me.clone();
                std::thread::spawn(move || {
                    let event = match rec.stop(local_stamp()) {
                        Ok(done) => {
                            println!(
                                "RESULT {} frames={} duration_cs={}",
                                done.path.display(),
                                done.stats.frames,
                                done.stats.total_cs
                            );
                            Event::Finished {
                                id,
                                path: done.path,
                            }
                        }
                        Err(message) => Event::FinishFailed { id, message },
                    };
                    me.update(move |c: &mut Ctl, _| c.dispatch(event));
                });
            }
            Effect::CancelCapture { id } => {
                if let Some(rec) = self.take_recording(id) {
                    println!("CANCELLED session={}", id.0);
                    // Stopping joins the capture thread: outside the UI.
                    std::thread::spawn(move || drop(rec));
                }
            }
            Effect::ShowResult { path } => self.show_result(Outcome::Saved(path)),
            Effect::ShowError { message } => {
                eprintln!("ERROR {message}");
                self.show_result(Outcome::Failed(message));
            }
            Effect::HideResult => {
                self.stop_preview();
                self.result.hide();
            }
        }
    }

    /// Esc discards the recording. The indicator does not receive focus (it is a non-activatable overlay),
    /// so Esc is a global shortcut that exists only during recording.
    fn arm_escape(&mut self, id: SessionId) {
        self.disarm_escape();
        let shortcut: Shortcut = "escape".parse().expect("escape");
        match self.me.register_shortcut(shortcut, move |c: &mut Ctl, _| {
            c.dispatch(Event::CancelRequested { id })
        }) {
            Ok(sid) => self.escape = Some(sid),
            // Without Esc, Stop and the shortcut keep working.
            Err(e) => eprintln!("ERROR Esc unavailable during recording: {e:?}"),
        }
    }

    fn disarm_escape(&mut self) {
        if let Some(sid) = self.escape.take() {
            let _ = self.me.unregister_shortcut(sid);
        }
    }

    fn stop_preview(&mut self) {
        if let Some(stop) = self.preview_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Decodes and plays the preview outside the UI; the window receives the file facts.
    fn start_preview(&mut self, path: std::path::PathBuf) {
        self.stop_preview();
        let stop = Arc::new(AtomicBool::new(false));
        self.preview_stop = Some(stop.clone());
        let pixels = self.preview.clone();
        let window = self.result.clone();
        std::thread::spawn(move || {
            let first = pixels.clone();
            let decoded = preview::decode(
                &path,
                preview::MAX_PX,
                preview::BUDGET,
                &stop,
                |w, h, px| first.set(w, h, px.to_vec()),
            );
            if stop.load(Ordering::Relaxed) {
                return;
            }
            match decoded {
                Ok(p) => {
                    let info = p.info;
                    window.update(move |s: &mut ResultUi, _| {
                        s.preview_state = PreviewState::Ready(info)
                    });
                    preview::play(p, pixels, stop);
                }
                Err(e) => {
                    eprintln!("ERROR preview: {e}");
                    window
                        .update(|s: &mut ResultUi, _| s.preview_state = PreviewState::Unavailable);
                }
            }
        });
    }

    fn show_result(&mut self, outcome: Outcome) {
        let size = outcome.size();
        match &outcome {
            Outcome::Saved(path) => self.start_preview(path.clone()),
            Outcome::Failed(_) => self.stop_preview(),
        }
        self.result
            .update(move |s: &mut ResultUi, tx: &mut rune::Tx| {
                s.set(outcome);
                tx.resize_window_instant(size);
            });
        self.result.place(
            DisplayTarget::UnderPointer,
            OverlayPlacement::Edge {
                edge: ScreenEdge::Bottom,
                margin: 80.0,
                align: Align::End,
                inset: 24.0,
            },
        );
        self.result.open();
    }

    fn open_selector(&mut self, id: SessionId) {
        let (x, y) = crate::platform::cursor_pos();
        let found = monitor_at(x, y).and_then(|h| monitor_geometry(h).map(|g| (h, g)));
        let Some((hmonitor, monitor)) = found else {
            self.dispatch(Event::SelectionCancelled { id });
            return;
        };
        let max = (self.settings.max_width, self.settings.max_height);
        self.selector
            .update(move |s: &mut Selector, _| s.reset(id, hmonitor, monitor, max));
        self.selector.place(
            DisplayTarget::Native(NativeDisplayId::Windows(hmonitor)),
            OverlayPlacement::FullScreen,
        );
        self.selector.open();
    }

    fn start_capture(&mut self, id: SessionId, target: Target) {
        self.unique += 1;
        let unique = self.unique;
        let opts = CaptureOptions {
            fps: self.settings.fps,
            cursor: self.settings.cursor,
        };
        let dir = self.settings.output_dir.clone();
        let me = self.me.clone();
        let failed = self.me.clone();
        std::thread::spawn(move || {
            std::thread::sleep(HIDE_GRACE);
            let notify: crate::capture::Notify = Arc::new(move |message: String| {
                failed
                    .update(move |c: &mut Ctl, _| c.dispatch(Event::CaptureFailed { id, message }))
            });
            let rec = Recording::start(target, opts, &dir, unique, notify);
            me.update(move |c: &mut Ctl, _| c.capture_ready(id, rec));
        });
    }

    fn register_initial_shortcut(&mut self) {
        let shortcut = self.settings.shortcut.clone();
        let result = shortcut
            .parse::<Shortcut>()
            .map_err(|e| format!("{e:?}"))
            .and_then(|sc| self.hotkey.set(Some(&sc)).map_err(|e| format!("{e:?}")));
        match result {
            Ok(()) => println!("READY shortcut={shortcut}"),
            Err(e) => {
                let message = format!(
                    "could not register shortcut {shortcut} ({e}). Choose another in Settings (tray icon)."
                );
                eprintln!("ERROR {message}");
                self.settings_window
                    .update(|s: &mut SettingsUi, _| s.recorder.mark_unregistered());
                self.show_result(Outcome::Failed(message));
            }
        }
    }

    fn apply_settings(&mut self, settings: Settings) {
        if let Err(e) = settings.save(&config_path()) {
            eprintln!("ERROR {e}");
        }
        self.settings = settings;
        let current = self.settings.clone();
        self.about_window
            .update(move |a: &mut About, _| a.set_settings(&current));
        self.refresh_tray();
    }

    fn open_about(&mut self) {
        self.about_window
            .update(|a: &mut About, _| a.copied = false);
        self.about_window.open();
    }

    /// The tray's menu and tooltip as the shortcut and the update now are.
    fn refresh_tray(&self) {
        let Some(tray) = &self.tray else { return };
        let release = self.update.as_ref().map(|update| &update.release);
        tray.set_menu(tray_menu(&self.settings.shortcut, release));
        tray.set_tooltip(tray_tooltip(&self.settings.shortcut, release));
    }

    /// The feed has a newer build: kept, offered in the tray and About, and logged once.
    fn offer_update(&mut self, source: PathBuf, release: Release) {
        if self.installing_update {
            return;
        }
        if self
            .update
            .as_ref()
            .is_some_and(|current| current.release == release)
        {
            return;
        }
        eprintln!("update: {} is available", release.label());
        let shown = release.clone();
        self.about_window
            .update(move |a: &mut About, _| a.set_update(shown));
        self.update = Some(AvailableUpdate { source, release });
        self.refresh_tray();
    }

    fn note_up_to_date(&mut self) {
        if self.installing_update {
            return;
        }
        if self.update.take().is_some() {
            self.refresh_tray();
        }
        self.about_window
            .update(|a: &mut About, _| a.set_status(Status::UpToDate));
    }

    fn update_check_failed(&mut self, message: String) {
        eprintln!("update: {message}");
        self.about_window
            .update(move |a: &mut About, _| a.set_status(Status::Failed(message)));
    }

    /// The About window's "Check now", off the UI thread.
    fn check_updates(&mut self) {
        if self.installing_update {
            return;
        }
        let Some(source) = update::source(&self.settings) else {
            self.about_window.update(|a: &mut About, _| {
                a.set_status(Status::Unavailable(update::NO_SOURCE.into()))
            });
            return;
        };
        self.about_window
            .update(|a: &mut About, _| a.set_status(Status::Checking));
        let me = self.me.clone();
        std::thread::spawn(move || match update::check(&source) {
            Ok(Some(release)) => {
                let shown = release.clone();
                let source_for = source.clone();
                me.update(move |c: &mut Ctl, _| {
                    // A manual check with the same release already offered must still leave the
                    // About line on "available", not on "checking".
                    c.about_window
                        .update(move |a: &mut About, _| a.set_update(shown));
                    c.offer_update(source_for, release);
                });
            }
            Ok(None) => me.update(|c: &mut Ctl, _| c.note_up_to_date()),
            Err(e) => me.update(move |c: &mut Ctl, _| c.update_check_failed(e)),
        });
    }

    /// The About window's "Install": copy, verify and run the setup. It asks this process to
    /// close through `grif://quit`; the new copy reads the note this one leaves.
    fn install_update(&mut self) {
        if self.installing_update {
            return;
        }
        let Some(AvailableUpdate { source, release }) = self.update.clone() else {
            return;
        };
        if !matches!(
            self.session.phase,
            Phase::Idle | Phase::Done { .. } | Phase::Error { .. }
        ) {
            self.about_window.update(|a: &mut About, _| {
                a.set_status(Status::Failed(
                    "Finish the current recording before updating.".into(),
                ))
            });
            return;
        }
        self.installing_update = true;
        let total = release.size;
        self.about_window.update(move |a: &mut About, _| {
            a.set_stage(update::Stage::Downloading { done: 0, total })
        });
        let me = self.me.clone();
        let about = self.about_window.clone();
        let label = release.label();
        std::thread::spawn(move || {
            let progress = about.clone();
            let result = update::install_with(&source, &release, move |stage| {
                let stage = stage.clone();
                progress.update(move |a: &mut About, _| a.set_stage(stage.clone()));
            });
            match result {
                Ok(()) => {
                    // Waiting for the installer. Should it never ask, say so and stay.
                    std::thread::sleep(Duration::from_secs(90));
                    let log = update::work_dir().join("setup.log");
                    me.update(move |c: &mut Ctl, _| {
                        c.update_failed(
                            label,
                            format!("The installer did not finish; see {}", log.display()),
                        )
                    });
                }
                Err(e) => me.update(move |c: &mut Ctl, _| c.update_failed(label, e)),
            }
        });
    }

    fn update_failed(&mut self, label: String, message: String) {
        eprintln!("update {label}: {message}");
        self.installing_update = false;
        self.about_window
            .update(move |a: &mut About, _| a.set_status(Status::Failed(message)));
    }

    /// What the update that started this process left to say.
    fn show_update_outcome(&mut self) {
        let Some(outcome) = update::take_outcome() else {
            return;
        };
        let failed = matches!(outcome, update::Outcome::Failed { .. });
        match &outcome {
            update::Outcome::Done { label, .. } => eprintln!("update: now {label}"),
            update::Outcome::Failed { label, log } => {
                eprintln!("update {label} failed; see {log}")
            }
        }
        self.about_window
            .update(move |a: &mut About, _| a.set_outcome(outcome));
        if failed {
            self.about_window.open();
        }
    }
}

fn tray_icon() -> TrayIcon {
    let (n, px) = crate::icon::app_icon(32);
    TrayIcon::rgba(n, n, px)
}

/// A link handed over by a later launch (`rune::single_instance`). The installer's
/// `grif://quit` closes this copy before replacing the files; an active recording is dropped,
/// which stops capture and removes its temporary file.
fn on_link(_: &mut Ctl, url: &str, tx: &mut rune::Tx) {
    if url.trim_end_matches('/') == QUIT_LINK {
        eprintln!("closing for the installer");
        tx.quit();
    }
}

/// The tray menu, with the update item when the feed offers one.
fn tray_menu(shortcut: &str, release: Option<&Release>) -> Vec<TrayItem> {
    let mut items = vec![TrayItem::action(
        "record",
        format!("Record region ({shortcut})"),
    )];
    if let Some(release) = release {
        items.push(TrayItem::action(
            "update",
            format!("Update to {}…", release.label()),
        ));
    }
    items.extend([
        TrayItem::action("output-folder", "Open GIF folder"),
        TrayItem::action("config", "Settings…"),
        TrayItem::action("about", "About Grif…"),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit"),
    ]);
    items
}

fn tray_tooltip(shortcut: &str, release: Option<&Release>) -> String {
    match release {
        Some(release) => format!("Grif — {shortcut} · update {} available", release.label()),
        None => format!("Grif — {shortcut}"),
    }
}

/// How often the update feed is read. It is a folder on this computer, so reading is cheap.
const UPDATE_EVERY: Duration = Duration::from_secs(60);

/// Reads the update feed a few seconds after the start, then every [`UPDATE_EVERY`], while
/// `check_for_updates` is on. Development builds, copies without the installer and copies with
/// no feed (none built in, no `update_source`) don't look: no thread, nothing polled. A feed set
/// in `config.json` later is read from the next start.
fn watch_updates(me: AppHandle<Ctl>, settings: &Settings) {
    if let Some(why) = update::unavailable() {
        eprintln!("update: off ({why})");
        return;
    }
    if update::source(settings).is_none() {
        eprintln!("update: off ({})", update::NO_SOURCE);
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        let mut last_error = String::new();
        loop {
            let (settings, _) = Settings::load_or_create(&config_path());
            if settings.check_for_updates
                && let Some(source) = update::source(&settings)
            {
                match update::check(&source) {
                    Ok(Some(release)) => {
                        last_error.clear();
                        let source_for = source.clone();
                        me.update(move |c: &mut Ctl, _| c.offer_update(source_for, release));
                    }
                    Ok(None) => {
                        last_error.clear();
                        me.update(|c: &mut Ctl, _| c.note_up_to_date());
                    }
                    // Said once, not every minute (the feed's folder may be gone for a while).
                    Err(e) => {
                        if e != last_error {
                            eprintln!("update: {e}");
                            last_error = e;
                        }
                    }
                }
            }
            std::thread::sleep(UPDATE_EVERY);
        }
    });
}

fn run_shell(action: ShellAction) {
    match action {
        ShellAction::Open(p) => crate::platform::open_path(&p),
        ShellAction::Reveal(p) => crate::platform::reveal_path(&p),
    }
}

/// Starts the resident application (tray and shortcut).
pub fn run() {
    crate::platform::enable_dpi_awareness();
    if !rune::single_instance("grif") {
        return;
    }
    // A launch that only asks the running copy to quit has nothing to do here: the link above
    // already reached it, or no Grif was running. Without this, the installer would start a new
    // tray process just to close it.
    if std::env::args().any(|arg| arg == QUIT_LINK) {
        return;
    }
    let loaded = Settings::load(&config_path());
    let (settings, settings_error) = (loaded.settings, loaded.error);
    // A first run shows Settings, so a new user sees that Grif is running (its tray icon may sit
    // in the overflow) and which shortcut records. The end-to-end test writes its config first.
    let first_run = loaded.created;
    let removed = crate::output::clean_orphans(&settings.output_dir);
    if removed > 0 {
        eprintln!("removed {removed} temporary files from previous runs");
    }

    let mut app = App::new(AppSpec::new(
        "Grif",
        (1.0, 1.0),
        || unreachable!("state is provided by App::init"),
        |_: &Ctl, _| el(),
    ))
    .windowless()
    // Required for unmodified Esc during recording.
    .allow_unmodified_shortcuts()
    .on_open_url(on_link);
    let me = app.handle();
    let hotkey = Hotkey {
        me: me.clone(),
        current: Arc::new(Mutex::new(None)),
    };
    let sink = sink_for(&me);

    let (selector, _) = app.window(
        WindowSpec::new(
            "selector",
            AppSpec {
                on_key: Some(selector::on_key),
                min_size: Some((1.0, 1.0)),
                ..AppSpec::new(
                    "Grif — Selection",
                    (800.0, 600.0),
                    || unreachable!(),
                    selector::view,
                )
            },
        )
        .state(Selector::new(sink.clone()))
        .options(WindowOptions {
            transparent: true,
            borderless: true,
            always_on_top: true,
            visible: false,
            resizable: false,
            min_size: Some((1.0, 1.0)),
            ..Default::default()
        }),
    );

    let indicator = app.overlay(
        OverlaySpec {
            name: "Grif — Recording",
            size: indicator::PILL,
            edge: ScreenEdge::Top,
            margin: 0.0,
            align: Align::Start,
            inset: 0.0,
            interactive: true,
            view: indicator::view,
        }
        .options(OverlayOptions {
            exclude_from_capture: true,
            input: OverlayInput::Regions,
            ..Default::default()
        })
        .poll(indicator::poll)
        .on_created(|c| {
            println!(
                "INDICATOR capture_exclusion={:?}",
                c.capabilities.capture_exclusion
            )
        }),
        Indicator::new(sink.clone()),
    );
    let (ind_show, ind_hide) = (indicator.clone(), indicator);
    let indicator = IndicatorOps {
        show: Box::new(move |id, hmonitor, layout: indicator::Layout| {
            let [x, y, width, height] = layout.window;
            ind_show.update(move |s: &mut Indicator, _| s.start(id, layout));
            ind_show.set_display(DisplayTarget::Native(NativeDisplayId::Windows(hmonitor)));
            ind_show.set_placement(Some(OverlayPlacement::Rect {
                x,
                y,
                width,
                height,
            }));
            ind_show.show();
        }),
        hide: Box::new(move || {
            ind_hide.update(|s: &mut Indicator, _| s.id = None);
            ind_hide.hide();
        }),
    };

    let result_state = ResultUi::new(sink.clone(), Arc::new(run_shell));
    let preview_pixels = result_state.preview.clone();
    let (result, _) = app.window(
        WindowSpec::new(
            "result",
            AppSpec {
                min_size: Some(result::SIZE_FAILED),
                fonts: kit::FONTS,
                families: kit::FAMILIES,
                ..AppSpec::new("Grif", result::SIZE, || unreachable!(), result::view)
            },
        )
        .state(result_state)
        .options(WindowOptions {
            visible: false,
            resizable: false,
            always_on_top: true,
            min_size: Some(result::SIZE_FAILED),
            max_size: Some(result::SIZE),
            ..Default::default()
        }),
    );

    let save_handle = me.clone();
    let register = hotkey.clone();
    let mut settings_state = SettingsUi::new(
        settings.clone(),
        std::rc::Rc::new(move |next: Option<&Shortcut>| register.set(next)),
        Arc::new(move |s: Settings| save_handle.update(move |c: &mut Ctl, _| c.apply_settings(s))),
    );
    settings_state.open_folder = Arc::new(crate::platform::open_path);
    let settings_state =
        settings_state.with_autostart(std::rc::Rc::new(crate::platform::RunAtSignIn));
    let (settings_window, _) = app.window(
        WindowSpec::new(
            "settings",
            AppSpec {
                min_size: Some(settings_ui::SIZE),
                fonts: kit::FONTS,
                families: kit::FAMILIES,
                ..AppSpec::new(
                    "Grif — Settings",
                    settings_ui::SIZE,
                    || unreachable!(),
                    settings_ui::view,
                )
            },
        )
        .state(settings_state)
        .options(WindowOptions {
            visible: false,
            resizable: false,
            min_size: Some(settings_ui::SIZE),
            max_size: Some(settings_ui::SIZE),
            ..Default::default()
        }),
    );
    let tray_settings = settings_window.clone();

    let check_handle = me.clone();
    let install_handle = me.clone();
    let about_state = About::new(&settings, config_path()).with_actions(
        Arc::new(move || check_handle.update(|c: &mut Ctl, _| c.check_updates())),
        Arc::new(move || install_handle.update(|c: &mut Ctl, _| c.install_update())),
    );
    let (about_window, _) = app.window(
        WindowSpec::new(
            "about",
            AppSpec {
                on_key: Some(about::on_key),
                min_size: Some(about::SIZE),
                fonts: kit::FONTS,
                families: kit::FAMILIES,
                ..AppSpec::new("Grif — About", about::SIZE, || unreachable!(), about::view)
            },
        )
        .state(about_state)
        .options(WindowOptions {
            visible: false,
            resizable: false,
            min_size: Some(about::SIZE),
            max_size: Some(about::SIZE),
            ..Default::default()
        }),
    );
    let tray_handle = me.clone();
    let tray = Tray::new(
        TraySpec::new("grif", "Grif", tray_icon())
            .tooltip(tray_tooltip(&settings.shortcut, None))
            .menu(tray_menu(&settings.shortcut, None)),
        move |event| match event {
            TrayEvent::Activate { .. } => {
                tray_handle.update(|c: &mut Ctl, _| c.dispatch(Event::Hotkey))
            }
            TrayEvent::Menu(id) if id == "record" => {
                tray_handle.update(|c: &mut Ctl, _| c.dispatch(Event::Hotkey))
            }
            // The folder as the settings are now, not as they were at startup.
            TrayEvent::Menu(id) if id == "output-folder" => tray_handle.update(|c: &mut Ctl, _| {
                let folder = &c.settings.output_dir;
                let _ = std::fs::create_dir_all(folder);
                crate::platform::open_path(folder);
            }),
            TrayEvent::Menu(id) if id == "config" => tray_settings.open(),
            TrayEvent::Menu(id) if id == "update" => {
                tray_handle.update(|c: &mut Ctl, _| c.open_about())
            }
            TrayEvent::Menu(id) if id == "about" => {
                tray_handle.update(|c: &mut Ctl, _| c.open_about())
            }
            TrayEvent::Menu(id) if id == "quit" => tray_handle.quit(),
            _ => {}
        },
    )
    .map_err(|e| eprintln!("tray unavailable: {e:?}"))
    .ok();

    let settings_for_updates = settings.clone();
    let me2 = me.clone();
    let app = app.init(move || Ctl {
        session: Session::default(),
        settings,
        recording: None,
        unique: 0,
        me: me2,
        selector,
        indicator,
        result,
        preview: preview_pixels,
        preview_stop: None,
        settings_window,
        about_window,
        hotkey,
        escape: None,
        update: None,
        installing_update: false,
        tray,
    });

    let open_settings = first_run || std::env::args().any(|a| a == "--settings");
    let open_about = std::env::args().any(|a| a == "--about");
    // After the host exists: register the shortcut and report configuration errors.
    let checker = me.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        checker.update(move |c: &mut Ctl, _| {
            if let Some(e) = settings_error {
                c.show_result(Outcome::Failed(e));
            }
            c.register_initial_shortcut();
            if open_settings {
                c.settings_window.open();
            }
            if open_about {
                c.open_about();
            }
            c.show_update_outcome();
        });
    });
    watch_updates(me.clone(), &settings_for_updates);
    app.run();
}
