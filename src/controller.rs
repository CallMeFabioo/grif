//! Session controller: runs events through the [`Session`] state machine and executes the
//! effects through a [`Backend`], keeping the active recording keyed by its [`SessionId`].
//!
//! Independent of Rune and Windows: the app's backend opens windows and starts real captures,
//! tests use a fake one. The backend's asynchronous work (capture start, finalization, the
//! duration limit) comes back later as calls to [`Controller::capture_ready`] and
//! [`Controller::dispatch`], in any order.

use std::collections::VecDeque;
use std::path::PathBuf;

use crate::session::{Effect, Event, Phase, Session, SessionId, Target};

/// What the controller asks of the outside world. Nothing here may block the UI thread.
pub trait Backend {
    /// A capture in progress. Dropping it cancels the capture, which may block: the controller
    /// never drops one itself, it hands it to [`Backend::finish`] or [`Backend::discard`].
    type Recording;

    /// Shows the selector for session `id`; `false` when it cannot (no monitor under the pointer).
    fn open_selector(&mut self, id: SessionId) -> bool;
    fn close_selector(&mut self);
    /// Starts capturing off the UI thread; the result comes back through
    /// [`Controller::capture_ready`].
    fn start_capture(&mut self, id: SessionId, target: Target);
    /// Sends `StopRequested { id }` once the configured duration limit elapses.
    fn arm_duration_limit(&mut self, id: SessionId);
    /// Shows the recording indicator and arms Esc for session `id`.
    fn show_indicator(&mut self, id: SessionId, target: Target);
    /// Hides the indicator and disarms Esc.
    fn hide_indicator(&mut self);
    /// Finalizes the GIF off the UI thread; the response is `Finished` or `FinishFailed`.
    fn finish(&mut self, id: SessionId, recording: Self::Recording);
    /// Cancels the capture and deletes its temporary file off the UI thread.
    fn discard(&mut self, id: SessionId, recording: Self::Recording);
    fn show_saved(&mut self, path: PathBuf);
    fn show_error(&mut self, message: String);
    fn hide_result(&mut self);
}

pub struct Controller<B: Backend> {
    session: Session,
    recording: Option<(SessionId, B::Recording)>,
    pub backend: B,
    /// Events raised while executing effects, handled in order after the current one.
    queue: VecDeque<Event>,
    dispatching: bool,
}

impl<B: Backend> Controller<B> {
    pub fn new(backend: B) -> Self {
        Self {
            session: Session::default(),
            recording: None,
            backend,
            queue: VecDeque::new(),
            dispatching: false,
        }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The session whose capture the controller holds, if any.
    pub fn recording_id(&self) -> Option<SessionId> {
        self.recording.as_ref().map(|(id, _)| *id)
    }

    pub fn dispatch(&mut self, event: Event) {
        self.queue.push_back(event);
        if self.dispatching {
            return;
        }
        self.dispatching = true;
        while let Some(event) = self.queue.pop_front() {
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
        self.dispatching = false;
    }

    /// A capture started by [`Backend::start_capture`] finished starting.
    ///
    /// Captures start off the UI thread and may finish in any order: one whose session is no
    /// longer waiting for it (cancelled, or replaced by a newer session) is discarded, and never
    /// takes the place of the capture the current session holds.
    pub fn capture_ready(&mut self, id: SessionId, result: Result<B::Recording, String>) {
        match result {
            Ok(recording) => {
                let awaited =
                    matches!(self.session.phase, Phase::Starting { id: cur, .. } if cur == id);
                if !awaited {
                    self.backend.discard(id, recording);
                    return;
                }
                self.recording = Some((id, recording));
                self.backend.arm_duration_limit(id);
                self.dispatch(Event::CaptureStarted { id });
            }
            Err(message) => self.dispatch(Event::CaptureFailed { id, message }),
        }
    }

    fn take_recording(&mut self, id: SessionId) -> Option<B::Recording> {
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
            Effect::OpenSelector { id } => {
                if !self.backend.open_selector(id) {
                    self.queue.push_back(Event::SelectionCancelled { id });
                }
            }
            Effect::CloseSelector => self.backend.close_selector(),
            Effect::StartCapture { id, target } => self.backend.start_capture(id, target),
            Effect::ShowIndicator { id, target } => self.backend.show_indicator(id, target),
            Effect::HideIndicator => self.backend.hide_indicator(),
            Effect::StopCapture { id } => match self.take_recording(id) {
                Some(rec) => self.backend.finish(id, rec),
                None => self.queue.push_back(Event::FinishFailed {
                    id,
                    message: "recording was not active".into(),
                }),
            },
            Effect::CancelCapture { id } => {
                if let Some(rec) = self.take_recording(id) {
                    self.backend.discard(id, rec);
                }
            }
            Effect::ShowResult { path } => self.backend.show_saved(path),
            Effect::ShowError { message } => self.backend.show_error(message),
            Effect::HideResult => self.backend.hide_result(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{MonitorGeometry, MonitorRect};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// What happened to each recording, by session.
    #[derive(Default)]
    struct Log {
        finished: Vec<u64>,
        discarded: Vec<u64>,
        /// Dropped by the controller itself (on the UI thread, outside finish/discard).
        dropped: Vec<u64>,
    }

    struct Rec {
        id: u64,
        log: Rc<RefCell<Log>>,
        ended: bool,
    }

    impl Drop for Rec {
        fn drop(&mut self) {
            if !self.ended {
                self.log.borrow_mut().dropped.push(self.id);
            }
        }
    }

    #[derive(Default)]
    struct Fake {
        log: Rc<RefCell<Log>>,
        started: Vec<u64>,
    }

    impl Fake {
        fn rec(&self, id: SessionId) -> Rec {
            Rec {
                id: id.0,
                log: self.log.clone(),
                ended: false,
            }
        }
    }

    impl Backend for Fake {
        type Recording = Rec;
        fn open_selector(&mut self, _: SessionId) -> bool {
            true
        }
        fn close_selector(&mut self) {}
        fn start_capture(&mut self, id: SessionId, _: Target) {
            self.started.push(id.0);
        }
        fn arm_duration_limit(&mut self, _: SessionId) {}
        fn show_indicator(&mut self, _: SessionId, _: Target) {}
        fn hide_indicator(&mut self) {}
        fn finish(&mut self, id: SessionId, mut rec: Rec) {
            rec.ended = true;
            self.log.borrow_mut().finished.push(id.0);
        }
        fn discard(&mut self, id: SessionId, mut rec: Rec) {
            rec.ended = true;
            self.log.borrow_mut().discarded.push(id.0);
        }
        fn show_saved(&mut self, _: PathBuf) {}
        fn show_error(&mut self, _: String) {}
        fn hide_result(&mut self) {}
    }

    fn target() -> Target {
        Target {
            hmonitor: 1,
            monitor: MonitorGeometry {
                origin: (0, 0),
                size: (1920, 1080),
                scale: 1.0,
            },
            rect: MonitorRect {
                x: 0,
                y: 0,
                w: 100,
                h: 100,
            },
        }
    }

    fn select(c: &mut Controller<Fake>) -> SessionId {
        c.dispatch(Event::Hotkey);
        let id = c.session().current_id().unwrap();
        c.dispatch(Event::SelectionConfirmed {
            id,
            target: target(),
        });
        id
    }

    #[test]
    fn a_capture_from_an_abandoned_session_does_not_replace_the_active_one() {
        let mut c = Controller::new(Fake::default());
        // Session 1 is abandoned (shortcut) before its capture finished starting.
        let old = select(&mut c);
        c.dispatch(Event::Hotkey);
        // Session 2 starts and records.
        let new = select(&mut c);
        let rec = c.backend.rec(new);
        c.capture_ready(new, Ok(rec));
        assert_eq!(c.recording_id(), Some(new));
        // Only now does session 1's capture finish starting.
        let rec = c.backend.rec(old);
        c.capture_ready(old, Ok(rec));

        assert!(
            c.backend.log.borrow().dropped.is_empty(),
            "no capture dropped on the UI thread"
        );
        assert_eq!(c.backend.log.borrow().discarded, vec![old.0]);
        assert_eq!(c.recording_id(), Some(new), "session 2 keeps its capture");
        c.dispatch(Event::StopRequested { id: new });
        assert_eq!(c.backend.log.borrow().finished, vec![new.0]);
    }

    #[test]
    fn a_full_session_finishes_its_recording() {
        let mut c = Controller::new(Fake::default());
        let id = select(&mut c);
        assert_eq!(c.backend.started, vec![id.0]);
        let rec = c.backend.rec(id);
        c.capture_ready(id, Ok(rec));
        c.dispatch(Event::Hotkey);
        assert_eq!(c.backend.log.borrow().finished, vec![id.0]);
        assert_eq!(c.recording_id(), None);
    }
}
