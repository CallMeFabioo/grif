//! Region selector: focused, borderless, topmost window covering one monitor.
//! Drag to define the rectangle; release to confirm; Esc cancels.

use std::sync::Arc;

use rune::tok::type_;
use rune::{Color, Cursor, Cx, Drag, El, Key, KeyEvent, Phase, Tx, el, text};

use crate::geometry::{LogicalPoint, MonitorGeometry, SelectionError};
use crate::session::{Event, SessionId, Target};

/// Where the selector sends the result (the controller).
pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

pub struct Selector {
    pub id: Option<SessionId>,
    pub hmonitor: isize,
    pub monitor: MonitorGeometry,
    pub max: (u32, u32),
    pub drag: Option<(LogicalPoint, LogicalPoint)>,
    pub message: Option<String>,
    pub sink: Sink,
}

impl Selector {
    pub fn new(sink: Sink) -> Self {
        Self {
            id: None,
            hmonitor: 0,
            monitor: MonitorGeometry {
                origin: (0, 0),
                size: (1920, 1080),
                scale: 1.0,
            },
            max: (1920, 1200),
            drag: None,
            message: None,
            sink,
        }
    }

    pub fn reset(
        &mut self,
        id: SessionId,
        hmonitor: isize,
        monitor: MonitorGeometry,
        max: (u32, u32),
    ) {
        self.id = Some(id);
        self.hmonitor = hmonitor;
        self.monitor = monitor;
        self.max = max;
        self.drag = None;
        self.message = None;
    }

    fn send(&mut self, event: Event) {
        // After sending, the selector no longer belongs to any session.
        self.id = None;
        self.drag = None;
        (self.sink)(event);
    }

    pub fn cancel(&mut self) {
        if let Some(id) = self.id {
            self.send(Event::SelectionCancelled { id });
        }
    }

    pub fn on_drag(&mut self, d: &Drag) {
        let Some(id) = self.id else { return };
        let p = LogicalPoint { x: d.x, y: d.y };
        match d.phase {
            Phase::Down => {
                self.message = None;
                self.drag = Some((p, p));
            }
            Phase::Move => {
                if let Some((a, _)) = self.drag {
                    self.drag = Some((a, p));
                }
            }
            Phase::Up => {
                let Some((a, _)) = self.drag.take() else {
                    return;
                };
                if d.cancelled() {
                    return;
                }
                match self.monitor.selection(a, p, self.max) {
                    Ok(rect) => {
                        let target = Target {
                            hmonitor: self.hmonitor,
                            monitor: self.monitor,
                            rect,
                        };
                        self.send(Event::SelectionConfirmed { id, target });
                    }
                    // A click without dragging: continue selecting.
                    Err(SelectionError::Empty) => {}
                    Err(e) => self.message = Some(e.to_string()),
                }
            }
        }
    }
}

pub fn on_key(s: &mut Selector, ev: &KeyEvent, _: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        s.cancel();
        return true;
    }
    false
}

/// Lightweight, so live content remains visible while choosing the area.
pub const MASK: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.2,
};
const ACCENT: Color = Color {
    r: 0.95,
    g: 0.25,
    b: 0.25,
    a: 1.0,
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> El {
    el().absolute(x, y).size(w.max(0.0), h.max(0.0))
}

pub fn view(s: &Selector, cx: &mut Cx<Selector>) -> El {
    let [vw, vh] = cx.layout_size("root").unwrap_or([
        (f64::from(s.monitor.size.0) / s.monitor.scale) as f32,
        (f64::from(s.monitor.size.1) / s.monitor.scale) as f32,
    ]);
    let mut root = el()
        .key("root")
        .w_full()
        .h_full()
        .cursor(Cursor::Crosshair)
        .on_drag(|s: &mut Selector, d: &mut Drag, _: &mut Tx| s.on_drag(d));
    match s.drag {
        None => {
            let hint = s
                .message
                .as_deref()
                .unwrap_or("Drag to select an area · Esc cancels");
            root = root.child(rect(0.0, 0.0, vw, vh).fill(MASK)).child(
                el().absolute(0.0, 0.0).w_full().h_full().center().child(
                    el().key("hint")
                        .padding(14.0)
                        .radius(10.0)
                        .fill(Color::BLACK.alpha(0.7))
                        .child(text(hint).font(type_::TITLE).color(Color::WHITE)),
                ),
            );
        }
        Some((a, b)) => {
            let (x0, y0) = (a.x.min(b.x).clamp(0.0, vw), a.y.min(b.y).clamp(0.0, vh));
            let (x1, y1) = (a.x.max(b.x).clamp(0.0, vw), a.y.max(b.y).clamp(0.0, vh));
            let (w, h) = (x1 - x0, y1 - y0);
            let px = |v: f32| (f64::from(v) * s.monitor.scale).round() as u32;
            root = root
                .child(rect(0.0, 0.0, vw, y0).fill(MASK))
                .child(rect(0.0, y1, vw, vh - y1).fill(MASK))
                .child(rect(0.0, y0, x0, h).fill(MASK))
                .child(rect(x1, y0, vw - x1, h).fill(MASK))
                .child(
                    rect(x0 - 1.0, y0 - 1.0, w + 2.0, h + 2.0)
                        .key("selection")
                        .border(1.0, ACCENT),
                )
                .child(
                    el().key("dims")
                        .absolute(x0, (y1 + 6.0).min(vh - 24.0))
                        .px(6.0)
                        .py(2.0)
                        .radius(4.0)
                        .fill(Color::BLACK.alpha(0.75))
                        .child(
                            text(format!("{} × {}", px(x1) - px(x0), px(y1) - px(y0)))
                                .font(type_::LABEL)
                                .color(Color::WHITE),
                        ),
                );
        }
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::Mutex;

    fn runtime(events: Arc<Mutex<Vec<Event>>>, scale: f64) -> Runtime<Selector> {
        let sink: Sink = Arc::new(move |e| events.lock().unwrap().push(e));
        let mut s = Selector::new(sink);
        s.reset(
            SessionId(9),
            77,
            MonitorGeometry {
                origin: (-1600, 0),
                size: ((800.0 * scale) as u32, (600.0 * scale) as u32),
                scale,
            },
            (1920, 1200),
        );
        let env = Env {
            system_dark: true,
            scale: scale as f32,
        };
        let mut rt = Runtime::new(s, view, (800.0, 600.0), env);
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        rt
    }

    #[test]
    fn drag_and_drop_confirms_region_in_monitor_pixels() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut rt = runtime(events.clone(), 1.5);
        rt.pointer_down(300.0, 200.0);
        rt.pointer_move(200.0, 150.0);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.find("selection").is_some(),
            "rectangle visible during drag"
        );
        rt.pointer_move(100.0, 100.0);
        rt.pointer_up(100.0, 100.0);
        rt.frame(1.0 / 60.0);
        let ev = events.lock().unwrap();
        let Event::SelectionConfirmed { id, target } = &ev[0] else {
            panic!("{ev:?}")
        };
        assert_eq!(*id, SessionId(9));
        assert_eq!(target.hmonitor, 77);
        assert_eq!(
            (target.rect.x, target.rect.y, target.rect.w, target.rect.h),
            (150, 150, 300, 150)
        );
    }

    #[test]
    fn esc_cancels() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut rt = runtime(events.clone(), 1.0);
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(
            events.lock().unwrap()[0],
            Event::SelectionCancelled { id: SessionId(9) }
        );
        assert!(rt.state.id.is_none());
    }

    /// Reuse the selector after moving to a different display. A release from the
    /// old drag must not confirm a selection on the new monitor.
    #[tear_pbt::test(runs = 2000)]
    fn switching_monitors_discards_the_old_drag_and_uses_the_new_dpi() {
        use crate::geometry::MonitorRect;
        use tear_pbt::prelude::*;

        let display = r#gen::tuple((
            r#gen::i32_range(-8000..=8000),
            r#gen::i32_range(-4320..=4320),
            r#gen::u32_range(4..=8),
        ));
        // The real selector has one long-lived Rune runtime. Reset the session,
        // but avoid rebuilding the font system in every trial.
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut rt = runtime(events.clone(), 1.5);
        let initial = rt.state.monitor;
        property(
            (display, r#gen::u32_range(20..=500)),
            |_cx, ((x, y, dpi), w)| {
                events.lock().unwrap().clear();
                rt.state.reset(SessionId(9), 77, initial, (1920, 1200));
                rt.frame(0.0);
                rt.pointer_down(30.0, 40.0);
                rt.pointer_move(80.0, 90.0);
                rt.frame(1.0 / 60.0);
                prop_assert!(rt.state.drag.is_some());
                let monitor = MonitorGeometry {
                    origin: (x, y),
                    size: (800 * dpi / 4, 600 * dpi / 4),
                    scale: f64::from(dpi) / 4.0,
                };
                rt.state.reset(SessionId(10), 123, monitor, (1920, 1200));
                rt.pointer_up(100.0, 100.0);
                rt.pointer_down(100.0 + w as f32, 200.0);
                rt.pointer_move(100.0, 80.0);
                rt.pointer_up(100.0, 80.0);
                rt.frame(1.0 / 60.0);
                let expected = Event::SelectionConfirmed {
                    id: SessionId(10),
                    target: Target {
                        hmonitor: 123,
                        monitor,
                        rect: MonitorRect {
                            x: 25 * dpi,
                            y: 20 * dpi,
                            w: (w * dpi + 2) / 4,
                            h: 30 * dpi,
                        },
                    },
                };
                let received = events.lock().unwrap();
                prop_assert_eq!(received.as_slice(), &[expected]);
            },
        )
        .check();
    }

    #[test]
    fn click_without_drag_does_not_confirm() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut rt = runtime(events.clone(), 1.0);
        rt.pointer_down(50.0, 50.0);
        rt.pointer_up(50.0, 50.0);
        rt.frame(1.0 / 60.0);
        assert!(events.lock().unwrap().is_empty());
        assert_eq!(rt.state.id, Some(SessionId(9)));
    }
}
