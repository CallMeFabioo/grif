//! Model-based test of the session controller, served to tear (https://github.com/anomalyco/tear).
//!
//! The real [`Controller`] runs against a fake backend whose asynchronous work (capture start,
//! GIF finalization, duration limit) stays pending until the test delivers it, so tear explores
//! every order in which those responses and the user's actions can reach the UI thread.
//! Invariants are checked on the controller and the fake windows after every step.
//!
//! ```sh
//! cargo build --example tear_controller
//! tear test --host target/debug/examples/tear_controller.exe --runs 500
//! ```

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use grif::controller::{Backend, Controller};
use grif::geometry::{MonitorGeometry, MonitorRect};
use grif::session::{Event, Phase, SessionId, Target};
use serde::{Deserialize, Serialize};
use tear_host::{Choice, Failure, Host, HostCtx, Hosts, Test, TestInfo, World, serve_tests};

const HOST: &str = "grif";

/// What the user and the background threads can do next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Action {
    /// Global shortcut or tray "Record".
    Hotkey,
    /// Drag finished in the selector.
    Confirm {
        countdown: u32,
    },
    /// Esc in the selector.
    CancelSelection,
    /// Stop button on the indicator.
    Stop {
        id: u64,
    },
    Pause {
        id: u64,
    },
    Resume {
        id: u64,
    },
    /// Global Esc while recording (its callback may arrive late, with an older id).
    Esc {
        id: u64,
    },
    /// Close the result window.
    Dismiss,
    /// A background thread answers: capture started, GIF finalized, or duration limit reached.
    Deliver {
        serial: u64,
        ok: bool,
    },
    /// A live capture reports a failure (monitor unplugged, device lost).
    CaptureLost {
        id: u64,
    },
}

/// The app at rest, for tear's recordings and viewer.
#[derive(Serialize)]
struct Snapshot {
    phase: String,
    recording: Option<u64>,
    selector: Option<u64>,
    indicator: Option<u64>,
    countdown: Option<u64>,
    paused: Option<u64>,
    result: bool,
    pending: Vec<String>,
    live_captures: usize,
}

/// What happened to the captures, shared with each fake recording.
#[derive(Default)]
struct Log {
    /// Captures started and not yet finished or discarded.
    live: BTreeSet<u64>,
    /// Captures the controller dropped itself: on the UI thread, outside finish/discard.
    dropped: Vec<(u64, u64)>,
}

struct Rec {
    serial: u64,
    id: u64,
    log: Arc<Mutex<Log>>,
    ended: bool,
}

impl Rec {
    fn end(mut self) {
        self.ended = true;
        self.log.lock().unwrap().live.remove(&self.serial);
    }
}

impl Drop for Rec {
    fn drop(&mut self) {
        if !self.ended {
            let mut log = self.log.lock().unwrap();
            log.live.remove(&self.serial);
            log.dropped.push((self.serial, self.id));
        }
    }
}

/// Work a background thread has not answered yet.
enum Pending {
    Countdown {
        serial: u64,
        id: SessionId,
    },
    Start {
        serial: u64,
        id: SessionId,
    },
    Finish {
        serial: u64,
        id: SessionId,
        rec: Rec,
    },
    Limit {
        serial: u64,
        id: SessionId,
    },
}

impl Pending {
    fn serial(&self) -> u64 {
        match self {
            Pending::Countdown { serial, .. }
            | Pending::Start { serial, .. }
            | Pending::Finish { serial, .. }
            | Pending::Limit { serial, .. } => *serial,
        }
    }

    fn describe(&self) -> String {
        match self {
            Pending::Countdown { serial, id } => format!("#{serial} countdown s{}", id.0),
            Pending::Start { serial, id } => format!("#{serial} start s{}", id.0),
            Pending::Finish { serial, id, .. } => format!("#{serial} finish s{}", id.0),
            Pending::Limit { serial, id } => format!("#{serial} limit s{}", id.0),
        }
    }
}

#[derive(Default)]
struct Fake {
    log: Arc<Mutex<Log>>,
    serial: u64,
    pending: Vec<Pending>,
    selector: Option<SessionId>,
    indicator: Option<SessionId>,
    countdown_secs: u32,
    countdown: Option<SessionId>,
    paused: Option<SessionId>,
    result: bool,
    /// Highest session id seen, for stale Esc callbacks.
    last_id: u64,
}

impl Fake {
    fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }
}

impl Backend for Fake {
    type Recording = Rec;

    fn open_selector(&mut self, id: SessionId) -> bool {
        self.last_id = self.last_id.max(id.0);
        self.selector = Some(id);
        true
    }
    fn close_selector(&mut self) {
        self.selector = None;
    }
    fn countdown_secs(&self) -> u32 {
        self.countdown_secs
    }
    fn show_countdown(&mut self, id: SessionId, _: Target, _: u32) {
        self.countdown = Some(id);
        let serial = self.next_serial();
        self.pending.push(Pending::Countdown { serial, id });
    }
    fn start_capture(&mut self, id: SessionId, _: Target) {
        let serial = self.next_serial();
        self.pending.push(Pending::Start { serial, id });
    }
    fn show_indicator(&mut self, id: SessionId, _: Target, _: &Rec) {
        let serial = self.next_serial();
        self.pending.push(Pending::Limit { serial, id });
        self.indicator = Some(id);
    }
    fn set_paused(&mut self, rec: &Rec, paused: bool) {
        self.paused = paused.then_some(SessionId(rec.id));
    }
    fn hide_indicator(&mut self) {
        self.countdown = None;
        self.indicator = None;
    }
    fn finish(&mut self, id: SessionId, rec: Rec) {
        self.paused = None;
        let serial = self.next_serial();
        self.pending.push(Pending::Finish { serial, id, rec });
    }
    fn discard(&mut self, id: SessionId, rec: Rec) {
        if self.paused == Some(id) {
            self.paused = None;
        }
        rec.end();
    }
    fn show_saved(&mut self, _: PathBuf) {
        self.result = true;
    }
    fn show_error(&mut self, _: String) {
        self.result = true;
    }
    fn hide_result(&mut self) {
        self.result = false;
    }
}

fn target() -> Target {
    Target {
        hmonitor: 1,
        monitor: MonitorGeometry {
            origin: (-1920, 0),
            size: (1920, 1080),
            scale: 1.5,
        },
        rect: MonitorRect {
            x: 10,
            y: 10,
            w: 320,
            h: 200,
        },
    }
}

type App = Controller<Fake>;

fn phase_id(phase: &Phase) -> Option<SessionId> {
    match phase {
        Phase::Selecting { id }
        | Phase::Countdown { id, .. }
        | Phase::Starting { id, .. }
        | Phase::Recording { id, .. }
        | Phase::Paused { id, .. }
        | Phase::Finishing { id }
        | Phase::Done { id, .. } => Some(*id),
        Phase::Idle | Phase::Error { .. } => None,
    }
}

fn phase_name(phase: &Phase) -> String {
    let name = match phase {
        Phase::Idle => "idle",
        Phase::Selecting { .. } => "selecting",
        Phase::Countdown { .. } => "countdown",
        Phase::Starting { .. } => "starting",
        Phase::Recording { .. } => "recording",
        Phase::Paused { .. } => "paused",
        Phase::Finishing { .. } => "finishing",
        Phase::Done { .. } => "done",
        Phase::Error { .. } => "error",
    };
    match phase_id(phase) {
        Some(id) => format!("{name} s{}", id.0),
        None => name.to_owned(),
    }
}

/// Session ids the live captures belong to (held by the controller or being finalized).
fn live_ids(app: &App) -> BTreeSet<u64> {
    let mut ids: BTreeSet<u64> = app.recording_id().map(|id| id.0).into_iter().collect();
    for p in &app.backend.pending {
        if let Pending::Finish { id, .. } = p {
            ids.insert(id.0);
        }
    }
    ids
}

struct ControllerHost;

impl Host for ControllerHost {
    type App = App;
    type Action = Action;
    type Reply = String;
    type Snap = Snapshot;

    fn open(&self, _: &HostCtx) -> Result<App, Failure> {
        Ok(Controller::new(Fake::default()))
    }

    fn act(&self, app: &mut App, action: Action, _: &HostCtx) -> Result<String, Failure> {
        match action {
            Action::Hotkey => app.dispatch(Event::Hotkey),
            Action::Confirm { countdown } => {
                app.backend.countdown_secs = countdown;
                let id = app.backend.selector.ok_or_else(|| no("selector closed"))?;
                app.dispatch(Event::SelectionConfirmed {
                    id,
                    target: target(),
                });
            }
            Action::CancelSelection => {
                let id = app.backend.selector.ok_or_else(|| no("selector closed"))?;
                app.dispatch(Event::SelectionCancelled { id });
            }
            Action::Stop { id } => app.dispatch(Event::StopRequested { id: SessionId(id) }),
            Action::Pause { id } => app.dispatch(Event::PauseRequested { id: SessionId(id) }),
            Action::Resume { id } => app.dispatch(Event::ResumeRequested { id: SessionId(id) }),
            Action::Esc { id } => app.dispatch(Event::CancelRequested { id: SessionId(id) }),
            Action::Dismiss => app.dispatch(Event::Dismiss),
            Action::CaptureLost { id } => app.dispatch(Event::CaptureFailed {
                id: SessionId(id),
                message: "capture lost".into(),
            }),
            Action::Deliver { serial, ok } => {
                let at = app
                    .backend
                    .pending
                    .iter()
                    .position(|p| p.serial() == serial)
                    .ok_or_else(|| no("nothing pending with that serial"))?;
                match app.backend.pending.remove(at) {
                    Pending::Countdown { id, .. } => app.dispatch(Event::CountdownElapsed { id }),
                    Pending::Start { id, .. } => {
                        let result = if ok {
                            let serial = app.backend.next_serial();
                            app.backend.log.lock().unwrap().live.insert(serial);
                            Ok(Rec {
                                serial,
                                id: id.0,
                                log: app.backend.log.clone(),
                                ended: false,
                            })
                        } else {
                            Err("capture could not start".into())
                        };
                        app.capture_ready(id, result);
                    }
                    Pending::Finish { id, rec, .. } => {
                        rec.end();
                        app.dispatch(if ok {
                            Event::Finished {
                                id,
                                path: PathBuf::from(format!("Grif {}.gif", id.0)),
                            }
                        } else {
                            Event::FinishFailed {
                                id,
                                message: "disk full".into(),
                            }
                        });
                    }
                    Pending::Limit { id, .. } => app.dispatch(Event::StopRequested { id }),
                }
            }
        }
        Ok(phase_name(&app.session().phase))
    }

    fn observe(&self, app: &App, _: &HostCtx) -> Option<Snapshot> {
        let b = &app.backend;
        Some(Snapshot {
            phase: phase_name(&app.session().phase),
            recording: app.recording_id().map(|id| id.0),
            selector: b.selector.map(|id| id.0),
            indicator: b.indicator.map(|id| id.0),
            countdown: b.countdown.map(|id| id.0),
            paused: b.paused.map(|id| id.0),
            result: b.result,
            pending: b.pending.iter().map(Pending::describe).collect(),
            live_captures: b.log.lock().unwrap().live.len(),
        })
    }
}

fn no(why: &str) -> Failure {
    Failure::assert("choice", why)
}

fn fail(name: &str, message: String) -> Result<(), Failure> {
    Err(Failure::assert(name, message))
}

struct ControllerTest;

impl Test for ControllerTest {
    type State = ();
    type Action = Action;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "controller".to_owned(),
            description: Some(
                "Session controller: user actions and background responses in any order".to_owned(),
            ),
            max_steps: Some(30),
            bug: None,
            services: None,
            hosts: vec![HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(HOST, ControllerHost)
    }

    fn state(&self) {}

    fn choices(&self, w: &World<'_, ()>) -> Vec<Choice<Action>> {
        let app = w.app::<App>(HOST);
        let b = &app.backend;
        let mut out = vec![Choice::exact(Action::Hotkey).weight(3)];
        if b.selector.is_some() {
            for countdown in [0, 3, 5] {
                out.push(
                    Choice::exact(Action::Confirm { countdown }).weight(if countdown == 0 {
                        6
                    } else {
                        2
                    }),
                );
            }
            out.push(Choice::exact(Action::CancelSelection));
        }
        if let Some(id) = b.indicator {
            out.push(Choice::exact(Action::Stop { id: id.0 }).weight(2));
            out.push(
                Choice::exact(if b.paused.is_some() {
                    Action::Resume { id: id.0 }
                } else {
                    Action::Pause { id: id.0 }
                })
                .weight(5),
            );
        }
        if let Phase::Starting { id, .. }
        | Phase::Countdown { id, .. }
        | Phase::Recording { id, .. }
        | Phase::Paused { id, .. } = app.session().phase
        {
            out.push(Choice::exact(Action::Esc { id: id.0 }));
        }
        // A late Esc callback from an earlier session.
        if b.last_id > 1 {
            out.push(Choice::exact(Action::Esc { id: b.last_id - 1 }));
            if b.indicator.is_some() {
                out.push(Choice::exact(Action::Pause { id: b.last_id - 1 }));
                out.push(Choice::exact(Action::Resume { id: b.last_id - 1 }));
            }
        }
        if b.result {
            out.push(Choice::exact(Action::Dismiss));
        }
        for p in &b.pending {
            let serial = p.serial();
            out.push(Choice::exact(Action::Deliver { serial, ok: true }).weight(3));
            if matches!(p, Pending::Start { .. } | Pending::Finish { .. }) {
                out.push(Choice::exact(Action::Deliver { serial, ok: false }));
            }
        }
        for id in live_ids(app) {
            out.push(Choice::exact(Action::CaptureLost { id }));
        }
        out
    }

    fn act(&self, w: &mut World<'_, ()>, action: Action) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn check(&self, w: &World<'_, ()>) -> Result<(), Failure> {
        let app = w.app::<App>(HOST);
        let b = &app.backend;
        let phase = &app.session().phase;
        let log = b.log.lock().unwrap();

        if let Some((serial, id)) = log.dropped.first() {
            return fail(
                "capture-dropped-by-controller",
                format!(
                    "capture #{serial} of session {id} was dropped on the UI thread instead of being finished or discarded (in {})",
                    phase_name(phase)
                ),
            );
        }
        match (phase, app.recording_id()) {
            (Phase::Recording { id, .. } | Phase::Paused { id, .. }, Some(rid)) if rid == *id => {}
            (Phase::Recording { id, .. } | Phase::Paused { id, .. }, rid) => {
                return fail(
                    "recording-without-capture",
                    format!(
                        "session {} is recording but the controller holds {rid:?}",
                        id.0
                    ),
                );
            }
            (_, Some(rid)) => {
                return fail(
                    "stray-capture",
                    format!(
                        "the controller holds session {}'s capture in {}",
                        rid.0,
                        phase_name(phase)
                    ),
                );
            }
            (_, None) => {}
        }
        let expect_indicator = match phase {
            Phase::Recording { id, .. } | Phase::Paused { id, .. } => Some(*id),
            _ => None,
        };
        if b.indicator != expect_indicator {
            return fail(
                "indicator",
                format!("indicator {:?} in {}", b.indicator, phase_name(phase)),
            );
        }
        let expect_countdown = match phase {
            Phase::Countdown { id, .. } => Some(*id),
            _ => None,
        };
        let expect_paused = match phase {
            Phase::Paused { id, .. } => Some(*id),
            _ => None,
        };
        if b.countdown != expect_countdown || b.paused != expect_paused {
            return fail(
                "recording-mode",
                format!(
                    "countdown {:?}, paused {:?} in {}",
                    b.countdown,
                    b.paused,
                    phase_name(phase)
                ),
            );
        }
        let expect_selector = match phase {
            Phase::Selecting { id } => Some(*id),
            _ => None,
        };
        if b.selector != expect_selector {
            return fail(
                "selector",
                format!("selector {:?} in {}", b.selector, phase_name(phase)),
            );
        }
        let expect_result = matches!(phase, Phase::Done { .. } | Phase::Error { .. });
        if b.result != expect_result {
            return fail(
                "result-window",
                format!("result window shown={} in {}", b.result, phase_name(phase)),
            );
        }
        // Starting and countdown callbacks never own a capture. Finishing owns exactly one.
        let active = matches!(
            phase,
            Phase::Recording { .. } | Phase::Paused { .. } | Phase::Finishing { .. }
        );
        if log.live.len() != usize::from(active) {
            return fail(
                "leaked-capture",
                format!(
                    "{} capture(s) still running in {}",
                    log.live.len(),
                    phase_name(phase)
                ),
            );
        }
        Ok(())
    }
}

fn main() {
    let tests: Vec<Box<dyn tear_host::ErasedTest>> = vec![Box::new(ControllerTest)];
    if let Err(err) = serve_tests(tests) {
        eprintln!("tear_controller host error: {err}");
        std::process::exit(1);
    }
}
