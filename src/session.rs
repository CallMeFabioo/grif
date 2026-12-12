//! Recording session state machine.
//!
//! `step` does nothing itself: it returns effects for the controller to execute.
//! Every async response carries a [`SessionId`]; responses from older sessions are ignored
//! (or, if it is a capture that started late, cancelled).

use std::path::PathBuf;

use crate::geometry::{MonitorGeometry, MonitorRect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(pub u64);

/// What will be recorded: monitor identified by `HMONITOR` and the crop in monitor pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub hmonitor: isize,
    pub monitor: MonitorGeometry,
    pub rect: MonitorRect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Selecting { id: SessionId },
    Countdown { id: SessionId, target: Target },
    Starting { id: SessionId, target: Target },
    Recording { id: SessionId, target: Target },
    Paused { id: SessionId, target: Target },
    Finishing { id: SessionId },
    Done { id: SessionId, path: PathBuf },
    Error { message: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Global shortcut or "Record" tray item.
    Hotkey,
    /// Record the last confirmed crop again, after checking its display.
    RecordAgain(Target),
    /// Explicitly open a recording, including one from the tray.
    Preview(PathBuf),

    SelectionConfirmed {
        id: SessionId,
        target: Target,
    },
    SelectionCancelled {
        id: SessionId,
    },
    CountdownElapsed {
        id: SessionId,
    },
    PauseRequested {
        id: SessionId,
    },
    ResumeRequested {
        id: SessionId,
    },
    CaptureStarted {
        id: SessionId,
    },
    CaptureFailed {
        id: SessionId,
        message: String,
    },
    /// Stop button on the indicator or duration limit.
    StopRequested {
        id: SessionId,
    },
    /// Esc during recording: discard without generating a GIF.
    CancelRequested {
        id: SessionId,
    },
    Finished {
        id: SessionId,
        path: PathBuf,
    },
    SavedSilently {
        id: SessionId,
    },
    FinishFailed {
        id: SessionId,
        message: String,
    },
    /// Close the result/error window.
    Dismiss,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    OpenSelector {
        id: SessionId,
    },
    CloseSelector,
    ShowCountdown {
        id: SessionId,
        target: Target,
        seconds: u32,
    },
    SetPaused {
        id: SessionId,
        paused: bool,
    },
    StartCapture {
        id: SessionId,
        target: Target,
    },
    /// Stops and finalizes the GIF (response: `Finished` or `FinishFailed`).
    StopCapture {
        id: SessionId,
    },
    /// Interrupts and discards (no GIF).
    CancelCapture {
        id: SessionId,
    },
    ShowIndicator {
        id: SessionId,
        target: Target,
    },
    HideIndicator,
    ShowResult {
        path: PathBuf,
    },
    ShowError {
        message: String,
    },
    HideResult,
}

#[derive(Debug)]
pub struct Session {
    pub phase: Phase,
    next_id: u64,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            next_id: 1,
        }
    }
}

fn start(id: SessionId, target: Target, seconds: u32, close: Effect) -> (Phase, Vec<Effect>) {
    if matches!(seconds, 3 | 5) {
        (
            Phase::Countdown { id, target },
            vec![
                close,
                Effect::ShowCountdown {
                    id,
                    target,
                    seconds,
                },
            ],
        )
    } else {
        (
            Phase::Starting { id, target },
            vec![close, Effect::StartCapture { id, target }],
        )
    }
}
impl Session {
    pub fn available(&self) -> bool {
        matches!(
            self.phase,
            Phase::Idle | Phase::Done { .. } | Phase::Error { .. }
        )
    }

    pub fn current_id(&self) -> Option<SessionId> {
        match &self.phase {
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

    pub fn step(&mut self, event: Event) -> Vec<Effect> {
        self.step_with_countdown(event, 0)
    }

    pub fn step_with_countdown(&mut self, event: Event, seconds: u32) -> Vec<Effect> {
        use Effect as E;
        let phase = std::mem::replace(&mut self.phase, Phase::Idle);
        let (next, effects) = match (phase, event) {
            (
                Phase::Idle | Phase::Done { .. } | Phase::Error { .. },
                Event::RecordAgain(target),
            ) => {
                let id = SessionId(self.next_id);
                self.next_id += 1;
                start(id, target, seconds, E::HideResult)
            }
            (Phase::Idle | Phase::Done { .. } | Phase::Error { .. }, Event::Preview(path)) => {
                let id = SessionId(self.next_id);
                self.next_id += 1;
                (
                    Phase::Done {
                        id,
                        path: path.clone(),
                    },
                    vec![E::ShowResult { path }],
                )
            }
            // Start a new session (from idle, result, or error).
            (Phase::Idle | Phase::Done { .. } | Phase::Error { .. }, Event::Hotkey) => {
                let id = SessionId(self.next_id);
                self.next_id += 1;
                (
                    Phase::Selecting { id },
                    vec![E::HideResult, E::OpenSelector { id }],
                )
            }
            // The shortcut during selection cancels (equivalent to Esc).
            (Phase::Selecting { .. }, Event::Hotkey) => (Phase::Idle, vec![E::CloseSelector]),
            (Phase::Selecting { id }, Event::SelectionConfirmed { id: got, target })
                if got == id =>
            {
                start(id, target, seconds, E::CloseSelector)
            }
            (Phase::Selecting { id }, Event::SelectionCancelled { id: got }) if got == id => {
                (Phase::Idle, vec![E::CloseSelector])
            }
            (Phase::Countdown { id, target }, Event::CountdownElapsed { id: got }) if got == id => {
                (
                    Phase::Starting { id, target },
                    vec![E::HideIndicator, E::StartCapture { id, target }],
                )
            }
            (Phase::Countdown { .. }, Event::Hotkey) => (Phase::Idle, vec![E::HideIndicator]),
            (Phase::Countdown { id, .. }, Event::CancelRequested { id: got }) if got == id => {
                (Phase::Idle, vec![E::HideIndicator])
            }
            (Phase::Starting { id, target }, Event::CaptureStarted { id: got }) if got == id => (
                Phase::Recording { id, target },
                vec![E::ShowIndicator { id, target }],
            ),
            (Phase::Starting { id, .. }, Event::CaptureFailed { id: got, message })
                if got == id =>
            {
                (
                    Phase::Error {
                        message: message.clone(),
                    },
                    vec![E::HideIndicator, E::ShowError { message }],
                )
            }
            // Stop while still starting: discard, nothing recorded yet.
            (Phase::Starting { id, .. }, Event::Hotkey) => {
                (Phase::Idle, vec![E::HideIndicator, E::CancelCapture { id }])
            }
            (Phase::Recording { id, target }, Event::PauseRequested { id: got }) if got == id => (
                Phase::Paused { id, target },
                vec![E::SetPaused { id, paused: true }],
            ),
            (Phase::Paused { id, target }, Event::ResumeRequested { id: got }) if got == id => (
                Phase::Recording { id, target },
                vec![E::SetPaused { id, paused: false }],
            ),
            (Phase::Recording { id, .. } | Phase::Paused { id, .. }, Event::Hotkey) => (
                Phase::Finishing { id },
                vec![E::HideIndicator, E::StopCapture { id }],
            ),
            (
                Phase::Starting { id, .. } | Phase::Recording { id, .. } | Phase::Paused { id, .. },
                Event::CancelRequested { id: got },
            ) if got == id => (Phase::Idle, vec![E::HideIndicator, E::CancelCapture { id }]),
            (
                Phase::Recording { id, .. } | Phase::Paused { id, .. },
                Event::StopRequested { id: got },
            ) if got == id => (
                Phase::Finishing { id },
                vec![E::HideIndicator, E::StopCapture { id }],
            ),
            // Capture may fail during recording (monitor disconnected, for example).
            (
                Phase::Recording { id, .. } | Phase::Paused { id, .. },
                Event::CaptureFailed { id: got, message },
            ) if got == id => (
                Phase::Error {
                    message: message.clone(),
                },
                vec![
                    E::HideIndicator,
                    E::CancelCapture { id },
                    E::ShowError { message },
                ],
            ),
            (Phase::Finishing { id }, Event::SavedSilently { id: got }) if got == id => {
                (Phase::Idle, vec![])
            }
            (Phase::Finishing { id }, Event::Finished { id: got, path }) if got == id => (
                Phase::Done {
                    id,
                    path: path.clone(),
                },
                vec![E::ShowResult { path }],
            ),
            (Phase::Finishing { id }, Event::FinishFailed { id: got, message }) if got == id => (
                Phase::Error {
                    message: message.clone(),
                },
                vec![E::ShowError { message }],
            ),
            (Phase::Done { .. } | Phase::Error { .. }, Event::Dismiss) => {
                (Phase::Idle, vec![E::HideResult])
            }
            // A capture that started after the session was abandoned is cancelled.
            (phase, Event::CaptureStarted { id })
                if !matches!(phase,
                    Phase::Recording { id: current, .. } | Phase::Paused { id: current, .. } if current == id
                ) =>
            {
                (phase, vec![E::CancelCapture { id }])
            }
            // Any other combination (late, duplicate, or other-session events) is ignored.
            (phase, _) => (phase, vec![]),
        };
        self.phase = next;
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        Target {
            hmonitor: 42,
            monitor: MonitorGeometry {
                origin: (0, 0),
                size: (1920, 1080),
                scale: 1.0,
            },
            rect: MonitorRect {
                x: 10,
                y: 10,
                w: 100,
                h: 100,
            },
        }
    }

    fn started() -> (Session, SessionId) {
        let mut s = Session::default();
        s.step(Event::Hotkey);
        let id = s.current_id().unwrap();
        s.step(Event::SelectionConfirmed {
            id,
            target: target(),
        });
        s.step(Event::CaptureStarted { id });
        (s, id)
    }

    #[test]
    fn replay_and_history_cannot_interrupt_a_recording_or_reuse_its_callbacks() {
        let (mut s, id) = started();
        let path = PathBuf::from("recent.gif");
        for event in [Event::RecordAgain(target()), Event::Preview(path.clone())] {
            assert!(s.step(event).is_empty());
        }
        s.step(Event::Hotkey);
        s.step(Event::SavedSilently { id });
        assert_eq!(s.phase, Phase::Idle);
        s.step(Event::Preview(path.clone()));
        assert!(matches!(s.phase, Phase::Done { path: ref p, .. } if p == &path));
        let effects = s.step(Event::RecordAgain(target()));
        let next = s.current_id().unwrap();
        assert_ne!(next, id);
        assert_eq!(
            effects,
            vec![
                Effect::HideResult,
                Effect::StartCapture {
                    id: next,
                    target: target()
                }
            ]
        );
        assert!(s.step(Event::SavedSilently { id }).is_empty());
        assert!(matches!(s.phase, Phase::Starting { id: cur, .. } if cur == next));
    }

    #[test]
    fn esc_during_recording_discards_without_a_gif() {
        let (mut s, id) = started();
        let fx = s.step(Event::CancelRequested { id });
        assert_eq!(
            fx,
            vec![Effect::HideIndicator, Effect::CancelCapture { id }]
        );
        assert_eq!(s.phase, Phase::Idle);
        // A late Stop from the same session does nothing.
        assert!(s.step(Event::StopRequested { id }).is_empty());
        // Cancellation from another session is ignored.
        let (mut s, id) = started();
        assert!(
            s.step(Event::CancelRequested {
                id: SessionId(id.0 + 7)
            })
            .is_empty()
        );
        assert!(matches!(s.phase, Phase::Recording { .. }));
    }

    #[test]
    fn full_flow_from_shortcut_to_gif() {
        let mut s = Session::default();
        let fx = s.step(Event::Hotkey);
        let id = SessionId(1);
        assert_eq!(fx, vec![Effect::HideResult, Effect::OpenSelector { id }]);
        let fx = s.step(Event::SelectionConfirmed {
            id,
            target: target(),
        });
        assert_eq!(
            fx,
            vec![
                Effect::CloseSelector,
                Effect::StartCapture {
                    id,
                    target: target()
                }
            ]
        );
        let fx = s.step(Event::CaptureStarted { id });
        assert_eq!(
            fx,
            vec![Effect::ShowIndicator {
                id,
                target: target()
            }]
        );
        let fx = s.step(Event::Hotkey);
        assert_eq!(fx, vec![Effect::HideIndicator, Effect::StopCapture { id }]);
        assert_eq!(s.phase, Phase::Finishing { id });
        let path = PathBuf::from("a.gif");
        let fx = s.step(Event::Finished {
            id,
            path: path.clone(),
        });
        assert_eq!(fx, vec![Effect::ShowResult { path: path.clone() }]);
        assert_eq!(s.phase, Phase::Done { id, path });
        assert_eq!(s.step(Event::Dismiss), vec![Effect::HideResult]);
        assert_eq!(s.phase, Phase::Idle);
    }

    #[test]
    fn esc_cancels_selection() {
        let mut s = Session::default();
        s.step(Event::Hotkey);
        let id = s.current_id().unwrap();
        assert_eq!(
            s.step(Event::SelectionCancelled { id }),
            vec![Effect::CloseSelector]
        );
        assert_eq!(s.phase, Phase::Idle);
    }

    #[test]
    fn simultaneous_sessions_are_prevented() {
        let (mut s, id) = started();
        // Duplicate stop button: the second is ignored.
        s.step(Event::StopRequested { id });
        assert_eq!(s.step(Event::StopRequested { id }), vec![]);
        assert_eq!(s.phase, Phase::Finishing { id });
        // Shortcut during finalization does not open another selection.
        assert_eq!(s.step(Event::Hotkey), vec![]);
    }

    #[test]
    fn events_from_old_sessions_are_ignored() {
        let mut s = Session::default();
        s.step(Event::Hotkey);
        let old = s.current_id().unwrap();
        s.step(Event::SelectionCancelled { id: old });
        s.step(Event::Hotkey);
        let new = s.current_id().unwrap();
        assert_ne!(old, new);
        assert_eq!(
            s.step(Event::SelectionConfirmed {
                id: old,
                target: target()
            }),
            vec![]
        );
        assert_eq!(s.phase, Phase::Selecting { id: new });
        assert_eq!(
            s.step(Event::Finished {
                id: old,
                path: "x".into()
            }),
            vec![]
        );
        assert_eq!(
            s.step(Event::StopRequested { id: old }),
            vec![],
            "stopping another session does nothing"
        );
    }

    #[test]
    fn late_starting_capture_is_cancelled() {
        let mut s = Session::default();
        s.step(Event::Hotkey);
        let id = s.current_id().unwrap();
        s.step(Event::SelectionConfirmed {
            id,
            target: target(),
        });
        // User pressed the shortcut before capture started.
        assert_eq!(
            s.step(Event::Hotkey),
            vec![Effect::HideIndicator, Effect::CancelCapture { id }]
        );
        assert_eq!(s.phase, Phase::Idle);
        assert_eq!(
            s.step(Event::CaptureStarted { id }),
            vec![Effect::CancelCapture { id }]
        );
        assert_eq!(s.phase, Phase::Idle);
    }

    #[test]
    fn failures_enter_error_and_allow_a_new_session() {
        let (mut s, id) = started();
        let fx = s.step(Event::CaptureFailed {
            id,
            message: "monitor disconnected".into(),
        });
        assert!(fx.contains(&Effect::CancelCapture { id }));
        assert!(matches!(s.phase, Phase::Error { .. }));
        let fx = s.step(Event::Hotkey);
        assert!(matches!(fx[1], Effect::OpenSelector { .. }));

        let (mut s, id) = started();
        s.step(Event::Hotkey);
        s.step(Event::FinishFailed {
            id,
            message: "disk full".into(),
        });
        assert_eq!(
            s.phase,
            Phase::Error {
                message: "disk full".into()
            }
        );
    }
}
