//! Controller: owns the session. Receives events (shortcut, tray, selector, indicator, capture),
//! runs them through the state machine, and executes the effects.
//!
//! Runs on the UI thread; anything blocking (start/stop capture, finalize the GIF)
//! goes to dedicated threads, which respond via `AppHandle::update` carrying the `SessionId`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::{
    Align, App, AppHandle, AppSpec, DisplayTarget, NativeDisplayId, OverlayInput, OverlayOptions,
    OverlayPlacement, OverlaySpec, ScreenEdge, Shortcut, ShortcutError, ShortcutId, Tray,
    TrayEvent, TrayIcon, TrayItem, TraySpec, WindowOptions, WindowSpec, el,
};

use crate::capture::{CaptureOptions, Clock, Recording, local_stamp, monitor_at, monitor_geometry};
use crate::controller::{Backend, Controller};
use crate::favorites::{self, Favorite, Favorites};
use crate::recent::Recent;
use crate::session::{Event, Phase, SessionId, Target};
use crate::settings::{AfterSave, Settings, config_path};
use crate::ui::about::{self, About, Status};
use crate::ui::indicator::{self, Indicator};
use crate::ui::kit;
use crate::ui::preview;
use crate::ui::result::{self, Outcome, PreviewState, ResultUi, ShellAction};
use crate::ui::selector::{self, Selector, Sink};
use crate::ui::settings_ui::{self, SettingsUi};
use crate::update::{self, Feed, Release};

/// Waits after hiding the selector before capturing, so the compositor removes it from the screen.
const HIDE_GRACE: Duration = Duration::from_millis(150);

/// The link the installer opens with `grif.exe` before replacing the files: the resident copy
/// closes as if from the tray, dropping any recording and its temporary file.
pub const QUIT_LINK: &str = "grif://quit";

pub struct Ctl {
    /// The session, the active recording and the windows the session drives.
    flow: Controller<Shell>,
    me: AppHandle<Ctl>,
    settings_window: AppHandle<SettingsUi>,
    about_window: AppHandle<About>,
    hotkey: Hotkey,
    /// The newer build the feed offers, with the folder it came from.
    update: Option<AvailableUpdate>,
    installing_update: bool,
    tray: Option<Tray>,
    recent: Recent,
}

#[derive(Copy, Clone, Default)]
enum SelectionRequest {
    #[default]
    Region,
    Replay,
    Favorite(usize),
}

/// The session's side of the app: selector, indicator, result window and captures.
/// The [`Controller`] drives it through [`Backend`].
struct Shell {
    settings: Settings,
    unique: u64,
    me: AppHandle<Ctl>,
    selector: AppHandle<Selector>,
    indicator: IndicatorOps,
    result: AppHandle<ResultUi>,
    /// Only the in-process display handle is safe to reuse without reselecting.
    last: Option<selector::Confirmation>,
    request: SelectionRequest,
    favorites: Favorites,
    /// Stops the current preview thread.
    playback: Option<Arc<preview::Playback>>,
    export_stop: Option<Arc<AtomicBool>>,
    /// Only workers acquire this lock. A new capture waits for a cancelled one to exit.
    capture_slot: Arc<Mutex<()>>,
    /// Invalidated on cancellation, including during the compositor grace period.
    starting: Option<Arc<()>>,
    /// Global Esc, registered during countdown, startup, recording and pause.
    escape: Option<ShortcutId>,
}

#[derive(Clone)]
struct AvailableUpdate {
    source: Feed,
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
    show: Box<dyn Fn(SessionId, isize, indicator::Layout, indicator::Mode)>,
    hide: Box<dyn Fn()>,
}

/// Events sent to the controller from other threads.
fn sink_for(me: &AppHandle<Ctl>) -> Sink {
    let me = me.clone();
    Arc::new(move |e: Event| me.update(move |c: &mut Ctl, _| c.dispatch(e)))
}

impl Ctl {
    pub fn dispatch(&mut self, event: Event) {
        let before = std::mem::discriminant(&self.flow.session().phase);
        self.flow.dispatch(event);
        if before != std::mem::discriminant(&self.flow.session().phase) {
            self.refresh_tray();
        }
    }

    fn capture_ready(&mut self, id: SessionId, recording: Result<ActiveCapture, String>) {
        self.flow.capture_ready(id, recording);
        self.refresh_tray();
    }

    fn select(&mut self, request: SelectionRequest) {
        if self.flow.session().available() {
            self.flow.backend.request = request;
            self.dispatch(Event::Hotkey);
        }
    }

    fn confirm(&mut self, choice: selector::Confirmation) {
        let id = choice.id;
        if self.flow.session().phase != (Phase::Selecting { id }) {
            return;
        }
        let target = choice.target;
        let shell = &mut self.flow.backend;
        let edited = match shell.request {
            SelectionRequest::Favorite(i) => Some(i),
            _ => None,
        };
        if choice.favorite || edited.is_some() {
            let next = choice.favorite.then(|| Favorite {
                monitor: target.monitor,
                rect: target.rect,
                masks: choice.masks.clone(),
            });
            if let Err(message) = shell.favorites.update(edited, next) {
                self.dispatch(Event::SelectionCancelled { id });
                self.flow.backend.show_error(message);
                return;
            }
        }
        // Record again always reuses the masks. Replay is armed for this ID alone.
        shell.last = Some(choice);
        self.dispatch(Event::SelectionConfirmed { id, target });
    }

    fn settings(&self) -> &Settings {
        &self.flow.backend.settings
    }
}

/// The worker owns the native recording. Sending saves it, disconnecting discards it.
struct ActiveCapture {
    replay_secs: Option<u32>,
    clock: Arc<Clock>,
    save: std::sync::mpsc::SyncSender<()>,
}

impl Backend for Shell {
    type Recording = ActiveCapture;

    fn open_selector(&mut self, id: SessionId) -> bool {
        let favorite = if let SelectionRequest::Favorite(i) = self.request {
            let Some(item) = self.favorites.items.get(i).cloned() else {
                return false;
            };
            Some(item)
        } else {
            None
        };
        let (x, y) = favorite
            .as_ref()
            .map_or_else(crate::platform::cursor_pos, |f| f.monitor.origin);
        let found = monitor_at(x, y).and_then(|h| monitor_geometry(h).map(|g| (h, g)));
        let Some((hmonitor, monitor)) = found else {
            self.show_error("That display is no longer available. Select another region.".into());
            return false;
        };
        let max = (self.settings.max_width, self.settings.max_height);
        if let Some(item) = &favorite
            && let Err(message) = item.validate(monitor, max)
        {
            self.show_error(message);
            return false;
        }
        let full = favorite.is_none() && self.favorites.items.len() >= favorites::LIMIT;
        let replay = matches!(self.request, SelectionRequest::Replay);
        self.selector.update(move |s: &mut Selector, _| {
            s.reset(id, hmonitor, monitor, max);
            s.favorites_full = full;
            if let Some(f) = favorite
                && s.load_favorite(f.rect, f.masks).is_err()
            {
                s.cancel();
                return;
            }
            if replay {
                s.replay_secs = Some(10);
            }
        });
        self.selector.place(
            DisplayTarget::Native(NativeDisplayId::Windows(hmonitor)),
            OverlayPlacement::FullScreen,
        );
        self.selector.open();
        true
    }

    fn close_selector(&mut self) {
        self.request = SelectionRequest::Region;
        self.selector.hide();
    }

    fn countdown_secs(&self) -> u32 {
        self.settings.countdown_secs
    }

    fn show_countdown(&mut self, id: SessionId, target: Target, seconds: u32) {
        self.arm_escape(id);
        let deadline = Instant::now() + Duration::from_secs(u64::from(seconds));
        (self.indicator.show)(
            id,
            target.hmonitor,
            indicator::layout(&target),
            indicator::Mode::Countdown(deadline),
        );
        let me = self.me.clone();
        std::thread::spawn(move || {
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            me.update(move |c: &mut Ctl, _| c.dispatch(Event::CountdownElapsed { id }));
        });
    }

    fn start_capture(&mut self, id: SessionId, target: Target) {
        self.arm_escape(id);
        let pending = Arc::downgrade(self.starting.insert(Arc::new(())));
        let slot = self.capture_slot.clone();
        let Some(choice) = self.last.as_ref().filter(|choice| choice.target == target) else {
            self.me.update(move |c: &mut Ctl, _| {
                c.dispatch(Event::CaptureFailed {
                    id,
                    message: "Select a region before recording.".into(),
                })
            });
            return;
        };
        let replay_secs = choice.replay_secs.filter(|_| choice.id == id);
        if target.rect.w > self.settings.max_width || target.rect.h > self.settings.max_height {
            self.me.update(move |c: &mut Ctl, _| {
                c.dispatch(Event::CaptureFailed {
                    id,
                    message: "The last area exceeds the current size limit. Select another area."
                        .into(),
                })
            });
            return;
        }
        self.unique += 1;
        let unique = self.unique;
        let max = Duration::from_secs(u64::from(self.settings.max_duration_secs));
        let mode = self.settings.after_save;
        let opts = CaptureOptions {
            fps: self.settings.fps,
            cursor: self.settings.cursor,
            demo: self.settings.demo,
            masks: choice.masks.clone(),
            replay_secs,
        };
        let dir = self.settings.output_dir.clone();
        let me = self.me.clone();
        let failed = self.me.clone();
        std::thread::spawn(move || {
            std::thread::sleep(HIDE_GRACE);
            let _guard = slot.lock().unwrap_or_else(|e| e.into_inner());
            if pending.upgrade().is_none() {
                return;
            }
            let notify: crate::capture::Notify = Arc::new(move |message: String| {
                failed
                    .update(move |c: &mut Ctl, _| c.dispatch(Event::CaptureFailed { id, message }))
            });
            let rec = match Recording::start_limited(target, opts, &dir, unique, notify, max) {
                Ok(rec) => rec,
                Err(message) => {
                    me.update(move |c: &mut Ctl, _| c.capture_ready(id, Err(message)));
                    return;
                }
            };
            if pending.upgrade().is_none() {
                return;
            }
            let (save, command) = std::sync::mpsc::sync_channel(1);
            let active = ActiveCapture {
                replay_secs,
                clock: rec.clock.clone(),
                save,
            };
            me.update(move |c: &mut Ctl, _| c.capture_ready(id, Ok(active)));
            if command.recv().is_ok() {
                finish_recording(me, id, rec, mode);
            }
        });
    }

    fn show_indicator(&mut self, id: SessionId, target: Target, rec: &ActiveCapture) {
        self.starting = None;
        let clock = rec.clock.clone();
        let replay_secs = rec.replay_secs;
        let mode = indicator::Mode::Recording(Arc::new(move || {
            let (elapsed, paused) = clock.progress();
            indicator::Progress {
                seconds: elapsed.as_secs(),
                paused,
                bytes: clock.encoded_bytes(),
                replay_secs,
            }
        }));
        (self.indicator.show)(id, target.hmonitor, indicator::layout(&target), mode);
        if replay_secs.is_some() {
            return;
        }
        let clock = rec.clock.clone();
        let me = self.me.clone();
        std::thread::spawn(move || {
            if clock.wait_for_limit() {
                me.update(move |c: &mut Ctl, _| c.dispatch(Event::StopRequested { id }));
            }
        });
    }

    fn set_paused(&mut self, rec: &ActiveCapture, paused: bool) {
        rec.clock.set_paused(paused);
    }

    fn hide_indicator(&mut self) {
        self.starting = None;
        (self.indicator.hide)();
        self.disarm_escape();
    }

    fn finish(&mut self, id: SessionId, rec: ActiveCapture) {
        rec.clock.stop();
        if rec.save.try_send(()).is_err() {
            self.me.update(move |c: &mut Ctl, _| {
                c.dispatch(Event::FinishFailed {
                    id,
                    message: "recording worker stopped unexpectedly".into(),
                })
            });
        }
    }

    fn discard(&mut self, id: SessionId, rec: ActiveCapture) {
        rec.clock.stop();
        println!("CANCELLED session={}", id.0);
    }

    fn show_saved(&mut self, path: PathBuf) {
        self.show_outcome(Outcome::Saved(path));
    }

    fn show_error(&mut self, message: String) {
        eprintln!("ERROR {message}");
        self.show_outcome(Outcome::Failed(message));
    }

    fn hide_result(&mut self) {
        self.stop_preview();
        self.result.hide();
    }
}

fn finish_recording(me: AppHandle<Ctl>, id: SessionId, rec: Recording, mode: AfterSave) {
    let done = match rec.stop(local_stamp()) {
        Ok(done) => done,
        Err(message) => {
            me.update(move |c: &mut Ctl, _| c.dispatch(Event::FinishFailed { id, message }));
            return;
        }
    };
    println!(
        "RESULT {} frames={} duration_cs={}",
        done.path.display(),
        done.stats.frames,
        done.stats.total_cs
    );
    let copied = (mode != AfterSave::Preview).then(|| crate::file_actions::copy_file(&done.path));
    me.update(move |c: &mut Ctl, _| {
        if c.flow.session().phase != (Phase::Finishing { id }) {
            return;
        }
        c.recent.update(None, Some(&done.path));
        c.refresh_tray();
        if mode == AfterSave::CopyOnly && matches!(copied, Some(Ok(()))) {
            c.dispatch(Event::SavedSilently { id });
            return;
        }
        c.dispatch(Event::Finished {
            id,
            path: done.path,
        });
        if let Some(result) = copied {
            c.flow
                .backend
                .result
                .update(move |s: &mut ResultUi, _| match result {
                    Ok(()) => s.copied = true,
                    Err(e) => s.notice = Some(format!("Saved. Couldn't copy the file. {e}")),
                });
        }
    });
}

impl Shell {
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
        if let Some(stop) = self.export_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(playback) = self.playback.take() {
            playback.close();
        }
    }

    /// Decodes and plays the preview outside the UI; the window receives the file facts.
    fn start_preview(
        &mut self,
        path: PathBuf,
        pixels: rune::Pixels,
        playback: Arc<preview::Playback>,
    ) {
        self.playback = Some(playback.clone());

        let window = self.result.clone();
        std::thread::spawn(move || {
            let first = pixels.clone();
            let decoded = preview::decode(
                &path,
                preview::MAX_PX,
                preview::BUDGET,
                &playback.stop,
                |w, h, px| first.set(w, h, px.to_vec()),
            );
            if playback.stop.load(Ordering::Relaxed) {
                return;
            }
            match decoded {
                Ok(p) => {
                    let info = p.info;
                    let cancelled = playback.clone();
                    window.update(move |s: &mut ResultUi, _| {
                        if !cancelled.stop.load(Ordering::Relaxed) {
                            s.preview_state = PreviewState::Ready(info);
                        }
                    });
                    preview::play(p, &path, pixels, playback);
                }
                Err(e) => {
                    eprintln!("ERROR preview: {e}");
                    window.update(move |s: &mut ResultUi, _| {
                        if !playback.stop.load(Ordering::Relaxed) {
                            s.preview_state = PreviewState::Unavailable;
                        }
                    });
                }
            }
        });
    }

    fn show_outcome(&mut self, outcome: Outcome) {
        let size = outcome.size();
        let path = match &outcome {
            Outcome::Saved(path) => Some(path.clone()),
            Outcome::Failed(_) => None,
        };
        let pixels = rune::Pixels::new();
        let view = pixels.clone();
        let playback = Arc::new(preview::Playback::default());
        let control = playback.clone();
        let can_repeat = self.last.is_some();
        self.stop_preview();
        self.result
            .update(move |s: &mut ResultUi, tx: &mut rune::Tx| {
                s.set(outcome);
                s.preview = view;
                s.playback = control;
                s.can_repeat = can_repeat;
                tx.resize_window_instant(size);
            });
        if let Some(path) = path {
            self.start_preview(path, pixels, playback);
        }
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
}

impl Ctl {
    fn register_initial_shortcut(&mut self) {
        let shortcut = self.settings().shortcut.clone();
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
                self.flow.backend.show_outcome(Outcome::Failed(message));
            }
        }
    }

    fn apply_settings(&mut self, settings: Settings) {
        if let Err(e) = settings.save(&config_path()) {
            eprintln!("ERROR {e}");
        }
        self.flow.backend.settings = settings;
        let current = self.settings().clone();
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
        tray.set_menu(tray_menu(
            &self.settings().shortcut,
            release,
            self.flow.backend.last.is_some(),
            &self.recent,
            &self.flow.backend.favorites,
            &self.flow.session().phase,
        ));
        tray.set_tooltip(tray_tooltip(&self.settings().shortcut, release));
    }

    /// The feed has a newer build: kept, offered in the tray and About, and logged once.
    fn offer_update(&mut self, source: Feed, release: Release) {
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
        let Some(source) = update::source(self.settings()) else {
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
            self.flow.session().phase,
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
fn tray_menu(
    shortcut: &str,
    release: Option<&Release>,
    can_repeat: bool,
    recent: &Recent,
    favorites: &Favorites,
    phase: &Phase,
) -> Vec<TrayItem> {
    // Keep an explicit way to discard if Esc is already registered by another app.
    // A late menu action must never end the next recording.
    let active = match phase {
        Phase::Recording { id, .. } | Phase::Paused { id, .. } => Some(vec![
            TrayItem::action(
                format!("save-{}", id.0),
                format!("Stop and save ({shortcut})"),
            ),
            TrayItem::action(format!("discard-{}", id.0), "Discard recording"),
        ]),
        Phase::Countdown { id, .. } | Phase::Starting { id, .. } => Some(vec![TrayItem::action(
            format!("discard-{}", id.0),
            "Cancel recording",
        )]),
        Phase::Selecting { id } => Some(vec![TrayItem::action(
            format!("cancel-selection-{}", id.0),
            "Cancel selection",
        )]),
        Phase::Finishing { .. } => Some(vec![
            TrayItem::action("finishing", "Saving GIF…").enabled(false),
        ]),
        _ => None,
    };
    if let Some(mut items) = active {
        items.extend([TrayItem::Separator, TrayItem::action("quit", "Quit")]);
        return items;
    }
    let mut items = vec![TrayItem::action(
        "record",
        format!("Record region ({shortcut})"),
    )];
    items.push(TrayItem::action("again", "Record last region").enabled(can_repeat));
    items.push(TrayItem::action("replay", "Start replay…"));
    if !favorites.items.is_empty() {
        items.push(TrayItem::Separator);
        items.push(TrayItem::action("favorites", "Favorite regions").enabled(false));
        for (i, item) in favorites.items.iter().enumerate() {
            items.push(TrayItem::action(format!("favorite-{i}"), item.label()));
        }
        items.push(TrayItem::action(
            "clear-favorites",
            "Clear favorite regions",
        ));
    }
    if !recent.paths().is_empty() {
        items.push(TrayItem::Separator);
        items.push(TrayItem::action("recent", "Recent GIFs").enabled(false));
        for (index, path) in recent.paths().iter().enumerate() {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .replace('&', "&&");
            items.push(TrayItem::action(
                format!("recent-{index}"),
                settings_ui::shorten(&name, 52),
            ));
        }
        items.push(TrayItem::action("clear-recent", "Clear recent list"));
        items.push(TrayItem::Separator);
    }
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

/// How often the settings are reread, and a folder feed with them: reading a folder is cheap.
const UPDATE_EVERY: Duration = Duration::from_secs(60);

/// How often a feed on the network (GitHub by default) is read: one small request per copy.
const WEB_UPDATE_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// Reads the update feed a few seconds after the start, then every [`UPDATE_EVERY`] for a folder
/// and every [`WEB_UPDATE_EVERY`] for a URL, while `check_for_updates` is on (switching it on, or
/// changing the feed, checks at once). Development builds and copies without the installer don't
/// look: no thread, nothing polled.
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
        // The feed last read and when; None after the switch is turned off.
        let mut last: Option<(Feed, std::time::Instant)> = None;
        loop {
            let (settings, _) = Settings::load_or_create(&config_path());
            let feed = update::source(&settings).filter(|_| settings.check_for_updates);
            let due = feed.as_ref().is_some_and(|feed| match &last {
                Some((read, at)) if read == feed => {
                    let every = if feed.is_web() {
                        WEB_UPDATE_EVERY
                    } else {
                        UPDATE_EVERY
                    };
                    at.elapsed() >= every
                }
                _ => true,
            });
            if feed.is_none() {
                last = None;
            }
            if due && let Some(source) = feed {
                last = Some((source.clone(), std::time::Instant::now()));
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
                    // Said once, not at every check (the feed may be out of reach for a while).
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

impl Ctl {
    fn record_again(&mut self) {
        if let Some(last) = &self.flow.backend.last {
            self.dispatch(Event::RecordAgain(last.target));
        }
    }

    fn open_recent(&mut self, index: usize) {
        if !self.flow.session().available() {
            return;
        }
        if let Some(path) = self.recent.paths().get(index).cloned() {
            if !path.is_file() {
                self.recent.update(Some(&path), None);
                self.refresh_tray();
                self.flow
                    .backend
                    .show_error("That recording is no longer available.".into());
            } else {
                self.dispatch(Event::Preview(path));
            }
        }
    }

    fn run_shell(&mut self, action: ShellAction) {
        match action {
            ShellAction::Open(p) => crate::platform::open_path(&p),
            ShellAction::Reveal(p) => crate::platform::reveal_path(&p),
            ShellAction::RecordAgain => self.record_again(),
            ShellAction::Export(input, job) => self.export_file(input, job),
            ShellAction::Drag(path) => {
                if let Err(e) = crate::file_actions::drag_file(&path) {
                    self.flow
                        .backend
                        .result
                        .update(move |s: &mut ResultUi, _| s.notice = Some(e));
                }
            }
            ShellAction::Rename(p, name) => self.change_file(p, Some(name)),
            ShellAction::Recycle(p) => self.change_file(p, None),
        }
    }

    fn export_file(&mut self, input: PathBuf, job: result::Export) {
        let Phase::Done { id, path } = &self.flow.session().phase else {
            return;
        };
        if path != &input || self.flow.backend.export_stop.is_some() {
            return;
        }
        let id = *id;
        let cancel = Arc::new(AtomicBool::new(false));
        self.flow.backend.export_stop = Some(cancel.clone());
        let me = self.me.clone();
        std::thread::spawn(move || {
            let result = match job {
                result::Export::Optimize(max_bytes) => {
                    crate::optimize::optimize(&input, max_bytes, &cancel)
                }
                result::Export::Gif(options) => crate::edit::edit(&input, &options, &cancel),
                result::Export::Png(at) => crate::edit::extract_png(&input, at, &cancel),
            };
            me.update(move |c: &mut Ctl, _| {
                if let Ok(path) = &result
                    && !matches!(job, result::Export::Png(_))
                {
                    c.recent.update(None, Some(path));
                    c.refresh_tray();
                }
                if c.flow.session().current_id() != Some(id) || cancel.load(Ordering::Relaxed) {
                    return;
                }
                c.flow.backend.export_stop = None;
                match result {
                    Ok(path) if matches!(job, result::Export::Png(_)) => {
                        c.flow
                            .backend
                            .result
                            .update(|s: &mut ResultUi, _| s.panel = result::Panel::Edit);
                        crate::platform::reveal_path(&path);
                    }
                    Ok(path) => c.dispatch(Event::Preview(path)),
                    Err(e) => c.flow.backend.result.update(move |s: &mut ResultUi, _| {
                        s.panel = if matches!(job, result::Export::Optimize(_)) {
                            result::Panel::Main
                        } else {
                            result::Panel::Edit
                        };
                        s.notice = Some(e);
                    }),
                }
            });
        });
    }

    fn change_file(&mut self, old: PathBuf, name: Option<String>) {
        let Phase::Done { id, path } = &self.flow.session().phase else {
            return;
        };
        if *path != old {
            return;
        }
        let id = *id;
        let me = self.me.clone();
        std::thread::spawn(move || {
            let result = match name {
                Some(name) => crate::file_actions::rename_gif(&old, &name).map(Some),
                None => crate::file_actions::recycle_gif(&old).map(|()| None),
            };
            me.update(move |c: &mut Ctl, _| {
                if let Ok(new) = &result {
                    c.recent.update(Some(&old), new.as_deref());
                    c.refresh_tray();
                }
                if c.flow.session().current_id() != Some(id) {
                    return;
                }
                match result {
                    Ok(Some(new)) => c.dispatch(Event::Preview(new)),
                    Ok(None) => c.dispatch(Event::Dismiss),
                    Err(message) => c.flow.backend.result.update(move |s: &mut ResultUi, _| {
                        s.notice = Some(message);
                        s.panel = result::Panel::Files;
                    }),
                }
            });
        });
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

    let confirmed = me.clone();
    let confirmation: selector::Confirm =
        Arc::new(move |choice| confirmed.update(move |c: &mut Ctl, _| c.confirm(choice)));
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
        .state(Selector::new(sink.clone()).with_confirmation(confirmation))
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
        show: Box::new(move |id, hmonitor, layout: indicator::Layout, mode| {
            let [x, y, width, height] = layout.window;
            ind_show.update(move |s: &mut Indicator, _| s.show(id, layout, mode));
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
            ind_hide.update(|s: &mut Indicator, _| s.hide());
            ind_hide.hide();
        }),
    };

    let shell_handle = me.clone();
    let result_state = ResultUi::new(
        sink.clone(),
        Arc::new(move |action| {
            shell_handle.update(move |c: &mut Ctl, _| c.run_shell(action));
        }),
    );
    let (result, _) = app.window(
        WindowSpec::from_app(
            "result",
            App::new(AppSpec {
                min_size: Some(result::SIZE_FAILED),
                fonts: kit::FONTS,
                families: kit::FAMILIES,
                ..AppSpec::new("Grif", result::SIZE, || unreachable!(), result::view)
            })
            .on_close(|s: &mut ResultUi, _| (s.sink)(Event::Dismiss)),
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
    let recent = Recent::load(&config_path());
    let favorites = Favorites::load(&config_path());
    let tray_handle = me.clone();
    let tray = Tray::new(
        TraySpec::new("grif", "Grif", tray_icon())
            .tooltip(tray_tooltip(&settings.shortcut, None))
            .menu(tray_menu(
                &settings.shortcut,
                None,
                false,
                &recent,
                &favorites,
                &Phase::Idle,
            )),
        move |event| match event {
            TrayEvent::Activate { .. } => {
                tray_handle.update(|c: &mut Ctl, _| c.dispatch(Event::Hotkey))
            }
            TrayEvent::Menu(id) if id == "record" => {
                tray_handle.update(|c: &mut Ctl, _| c.select(SelectionRequest::Region))
            }
            TrayEvent::Menu(key)
                if key.starts_with("save-")
                    || key.starts_with("discard-")
                    || key.starts_with("cancel-selection-") =>
            {
                if let Some((action, n)) = key.rsplit_once('-')
                    && let Ok(n) = n.parse()
                {
                    let id = SessionId(n);
                    let event = match action {
                        "save" => Event::StopRequested { id },
                        "discard" => Event::CancelRequested { id },
                        _ => Event::SelectionCancelled { id },
                    };
                    tray_handle.update(move |c: &mut Ctl, _| c.dispatch(event));
                }
            }
            TrayEvent::Menu(id) if id == "again" => {
                tray_handle.update(|c: &mut Ctl, _| c.record_again())
            }
            TrayEvent::Menu(id) if id == "replay" => {
                tray_handle.update(|c: &mut Ctl, _| c.select(SelectionRequest::Replay))
            }
            TrayEvent::Menu(id) if id.starts_with("favorite-") => {
                if let Ok(i) = id["favorite-".len()..].parse() {
                    tray_handle
                        .update(move |c: &mut Ctl, _| c.select(SelectionRequest::Favorite(i)));
                }
            }
            TrayEvent::Menu(id) if id == "clear-favorites" => {
                tray_handle.update(|c: &mut Ctl, _| {
                    if c.flow.session().available() {
                        if let Err(e) = c.flow.backend.favorites.update(None, None) {
                            c.flow.backend.show_error(e);
                        }
                        c.refresh_tray();
                    }
                })
            }
            TrayEvent::Menu(id) if id == "clear-recent" => tray_handle.update(|c: &mut Ctl, _| {
                c.recent.update(None, None);
                c.refresh_tray();
            }),
            TrayEvent::Menu(id) if id.starts_with("recent-") => {
                if let Ok(i) = id["recent-".len()..].parse() {
                    tray_handle.update(move |c: &mut Ctl, _| c.open_recent(i));
                }
            }
            // The folder as the settings are now, not as they were at startup.
            TrayEvent::Menu(id) if id == "output-folder" => tray_handle.update(|c: &mut Ctl, _| {
                let folder = &c.settings().output_dir;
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
        flow: Controller::new(Shell {
            settings,
            unique: 0,
            me: me2.clone(),
            selector,
            indicator,
            result,
            last: None,
            request: SelectionRequest::Region,
            favorites,
            playback: None,
            export_stop: None,
            capture_slot: Arc::new(Mutex::new(())),
            starting: None,
            escape: None,
        }),
        me: me2,
        settings_window,
        about_window,
        hotkey,
        update: None,
        installing_update: false,
        tray,
        recent,
    });

    let open_settings = first_run || std::env::args().any(|a| a == "--settings");
    let open_about = std::env::args().any(|a| a == "--about");
    // After the host exists: register the shortcut and report configuration errors.
    let checker = me.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        checker.update(move |c: &mut Ctl, _| {
            if let Some(e) = settings_error {
                c.flow.backend.show_outcome(Outcome::Failed(e));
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
