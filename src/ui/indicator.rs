//! Recording indicator: non-activatable overlay, excluded from capture, covering the recorded area.
//! Draws the selection frame (to see the crop while recording) and the pill with time and
//! Stop button. Only the button receives clicks (`OverlayInput::Regions` + `.hit()`); the rest of
//! the overlay lets the mouse pass to the apps underneath.

use std::time::{Duration, Instant};

use rune::tok::type_;
use rune::{Color, Cursor, Cx, El, Tx, el, row, text};

use super::selector::Sink;
use crate::geometry::MonitorGeometry;
use crate::session::{Event, SessionId, Target};

/// Pill size (time + Stop), in points.
pub const PILL: (f32, f32) = (270.0, 40.0);
/// Frame thickness, drawn outside the recorded area.
pub const BORDER: f32 = 2.0;

const RED: Color = Color {
    r: 0.92,
    g: 0.2,
    b: 0.2,
    a: 1.0,
};

/// Where the overlay sits on the monitor, and within it the frame and pill (logical points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// Overlay rectangle, local to the monitor.
    pub window: [f32; 4],
    /// Frame (selection expanded by `BORDER`), local to the overlay.
    pub frame: [f32; 4],
    /// Top-left corner of the pill, local to the overlay.
    pub pill: [f32; 2],
}

pub struct Indicator {
    pub id: Option<SessionId>,
    pub started: Option<Instant>,
    pub shown_secs: u64,
    pub layout: Layout,
    pub sink: Sink,
}

impl Indicator {
    pub fn new(sink: Sink) -> Self {
        Self {
            id: None,
            started: None,
            shown_secs: 0,
            layout: Layout {
                window: [0.0, 0.0, PILL.0, PILL.1],
                frame: [0.0; 4],
                pill: [0.0, 0.0],
            },
            sink,
        }
    }

    pub fn start(&mut self, id: SessionId, layout: Layout) {
        self.id = Some(id);
        self.started = Some(Instant::now());
        self.shown_secs = 0;
        self.layout = layout;
    }

    pub fn stop(&mut self) {
        if let Some(id) = self.id.take() {
            (self.sink)(Event::StopRequested { id });
        }
    }
}

/// Updates the clock once per second while recording.
pub fn poll(s: &mut Indicator, _: f64, tx: &mut Tx) -> bool {
    let Some(started) = s.started.filter(|_| s.id.is_some()) else {
        return false;
    };
    let secs = started.elapsed().as_secs();
    tx.wake_after(Duration::from_millis(250));
    let changed = secs != s.shown_secs;
    s.shown_secs = secs;
    changed
}

fn pill(s: &Indicator) -> El {
    let clock = format!("{:02}:{:02}", s.shown_secs / 60, s.shown_secs % 60);
    let stop = el()
        .key("stop")
        .hit()
        .role("button")
        .label("Stop recording")
        .cursor(Cursor::Pointer)
        .px(12.0)
        .py(6.0)
        .radius(8.0)
        .fill(RED)
        .child(text("■ Stop").font(type_::TITLE).color(Color::WHITE))
        .on_press(|s: &mut Indicator| s.stop());
    let [x, y] = s.layout.pill;
    row()
        .key("pill")
        .absolute(x, y)
        .size(PILL.0, PILL.1)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .fill(Color::BLACK.alpha(0.82))
        .child(el().size(10.0, 10.0).radius(5.0).fill(RED))
        .child(text(clock).font(type_::TITLE).color(Color::WHITE))
        .child(el().grow(1.0))
        .child(
            text("Esc cancels")
                .key("esc-hint")
                .font(type_::LABEL)
                .color(Color::WHITE.alpha(0.6)),
        )
        .child(stop)
}

pub fn view(s: &Indicator, _: &mut Cx<Indicator>) -> El {
    let [fx, fy, fw, fh] = s.layout.frame;
    el().w_full()
        .h_full()
        .child(
            el().key("frame")
                .absolute(fx, fy)
                .size(fw.max(0.0), fh.max(0.0))
                .border(BORDER, RED),
        )
        .child(pill(s))
}

/// Indicator layout for the session's selection.
pub fn layout(target: &Target) -> Layout {
    compute(&target.monitor, target.monitor.to_logical(target.rect))
}

fn compute(m: &MonitorGeometry, sel: [f32; 4]) -> Layout {
    let screen_w = (f64::from(m.size.0) / m.scale) as f32;
    let screen_h = (f64::from(m.size.1) / m.scale) as f32;
    let [px, py, pw, ph] = place_pill(screen_w, screen_h, sel);
    let [x, y, w, h] = sel;
    // Frame outside the selection; at the monitor edge it touches from inside.
    let f0 = ((x - BORDER).max(0.0), (y - BORDER).max(0.0));
    let f1 = (
        (x + w + BORDER).min(screen_w),
        (y + h + BORDER).min(screen_h),
    );
    let w0 = (f0.0.min(px), f0.1.min(py));
    let w1 = (f1.0.max(px + pw), f1.1.max(py + ph));
    Layout {
        window: [w0.0, w0.1, w1.0 - w0.0, w1.1 - w0.1],
        frame: [f0.0 - w0.0, f0.1 - w0.1, f1.0 - f0.0, f1.1 - f0.1],
        pill: [px - w0.0, py - w0.1],
    }
}

/// Pill below the selection, or above, or inside the top-right corner
/// (it is excluded from capture, but we avoid covering the area).
fn place_pill(screen_w: f32, screen_h: f32, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
    let (iw, ih) = PILL;
    let gap = 8.0;
    let ix = (x + w - iw).clamp(0.0, (screen_w - iw).max(0.0));
    let iy = if y + h + gap + ih <= screen_h {
        y + h + gap
    } else if y - gap - ih >= 0.0 {
        y - gap - ih
    } else {
        (y + gap).min(screen_h - ih)
    };
    [ix, iy, iw, ih]
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::{Arc, Mutex};

    const M: MonitorGeometry = MonitorGeometry {
        origin: (0, 0),
        size: (1920, 1080),
        scale: 1.0,
    };

    #[test]
    fn pill_stays_outside_the_selection_when_space_is_available() {
        let l = compute(&M, [100.0, 100.0, 400.0, 300.0]);
        let abs = |l: &Layout| (l.window[0] + l.pill[0], l.window[1] + l.pill[1]);
        assert_eq!(abs(&l), (230.0, 408.0), "below");
        let l = compute(&M, [100.0, 700.0, 400.0, 370.0]);
        assert_eq!(abs(&l).1, 700.0 - 8.0 - 40.0, "above");
        let l = compute(&M, [0.0, 0.0, 1920.0, 1080.0]);
        assert_eq!(abs(&l).1, 8.0, "full screen: inside, at the top");
    }

    #[test]
    fn frame_surrounds_the_selection_and_fits_the_overlay() {
        let l = compute(&M, [100.0, 100.0, 400.0, 300.0]);
        // Overlay covers from the frame to the pill (below).
        assert_eq!(l.window, [98.0, 98.0, 404.0, 350.0]);
        assert_eq!(l.pill, [132.0, 310.0]);
        assert_eq!(l.frame, [0.0, 0.0, 404.0, 304.0]);
        // Selection flush against the corner: the frame stays inside the monitor.
        let l = compute(&M, [0.0, 0.0, 1920.0, 1080.0]);
        assert_eq!(l.window, [0.0, 0.0, 1920.0, 1080.0]);
        assert_eq!(l.frame, [0.0, 0.0, 1920.0, 1080.0]);
        // 150% scale: everything in logical points.
        let m = MonitorGeometry {
            origin: (-1600, 0),
            size: (2400, 1500),
            scale: 1.5,
        };
        let l = compute(&m, [50.0, 50.0, 200.0, 100.0]);
        // The pill (270 pt) is wider than the selection and touches the left edge.
        assert_eq!(l.frame, [48.0, 0.0, 204.0, 104.0]);
        assert_eq!(l.window[0..2], [0.0, 48.0]);
    }

    fn runtime(events: Arc<Mutex<Vec<Event>>>) -> Runtime<Indicator> {
        let mut s = Indicator::new(Arc::new(move |e| events.lock().unwrap().push(e)));
        let l = compute(&M, [100.0, 100.0, 400.0, 300.0]);
        s.start(SessionId(3), l);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(s, view, (l.window[2], l.window[3]), env);
        rt.frame(0.0);
        rt
    }

    #[test]
    fn frame_and_pill_are_drawn_at_the_layout_positions() {
        let rt = runtime(Arc::new(Mutex::new(Vec::new())));
        let (fx, fy) = rt.find("frame").expect("frame");
        assert_eq!((fx, fy), (202.0, 152.0), "frame center");
        let (_, sy) = rt.find("stop").expect("button");
        assert!(sy > 310.0, "button in the pill below the area: {sy}");
    }

    #[test]
    fn click_inside_area_does_not_stop_but_button_stops_once() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut rt = runtime(events.clone());
        rt.pointer_down(200.0, 150.0);
        rt.pointer_up(200.0, 150.0);
        rt.frame(0.1);
        assert!(events.lock().unwrap().is_empty());
        let (x, y) = rt.find("stop").unwrap();
        for t in [0.2, 0.3] {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(t);
        }
        assert_eq!(
            *events.lock().unwrap(),
            vec![Event::StopRequested { id: SessionId(3) }]
        );
    }
}

/// Properties over monitor placement, DPI scale, resolution, and selections at each edge.
/// These stay in logical monitor coordinates, so they also catch accidentally scaling a
/// monitor's global origin into the overlay layout.
#[cfg(test)]
mod properties {
    use super::*;
    use crate::geometry::{MIN_SIDE, MonitorRect};
    use tear_pbt::prelude::*;

    const GAP: f32 = 8.0;
    const EPS: f32 = 0.001;

    /// Resolutions are large enough for the pill at every generated scale, including the
    /// smallest fitting dimensions. Origins intentionally include monitors to the left/above.
    fn monitor() -> Gen<MonitorGeometry> {
        r#gen::tuple((
            r#gen::i32_range(-16_000..=16_000),
            r#gen::i32_range(-9_000..=9_000),
            r#gen::u32_range(540..=7_680),
            r#gen::u32_range(80..=4_320),
            r#gen::f64_range(1.0..=2.0),
        ))
        .map(|(x, y, w, h, scale)| MonitorGeometry {
            origin: (x, y),
            size: (w, h),
            scale,
        })
    }

    // Exercise exact screen edges as well as centered selections.
    fn axis(edge: u32, fraction: f64, extent: u32) -> (u32, u32) {
        let length = MIN_SIDE + (f64::from(extent - MIN_SIDE) * fraction).round() as u32;
        let start = match edge {
            0 => 0,
            1 => (extent - length) / 2,
            _ => extent - length,
        };
        (start, length)
    }

    fn target() -> Gen<Target> {
        r#gen::tuple((
            monitor(),
            r#gen::u32_range(0..=2),
            r#gen::u32_range(0..=2),
            r#gen::f64_range(0.0..=1.0),
            r#gen::f64_range(0.0..=1.0),
        ))
        .map(|(monitor, ex, ey, fw, fh)| {
            let (x, w) = axis(ex, fw, monitor.size.0);
            let (y, h) = axis(ey, fh, monitor.size.1);
            Target {
                hmonitor: 42,
                monitor,
                rect: MonitorRect { x, y, w, h },
            }
        })
    }

    fn inside(rect: [f32; 4], width: f32, height: f32) -> bool {
        rect[0] >= -EPS
            && rect[1] >= -EPS
            && rect[0] + rect[2] <= width + EPS
            && rect[1] + rect[3] <= height + EPS
    }

    #[tear_pbt::test(runs = 2000)]
    fn indicator_layout_is_bounded_and_origin_independent() {
        property((target(),), |_cx, (target,)| {
            let monitor = target.monitor;
            let indicator_layout = layout(&target);
            let screen_w = (f64::from(monitor.size.0) / monitor.scale) as f32;
            let screen_h = (f64::from(monitor.size.1) / monitor.scale) as f32;
            let selection = monitor.to_logical(target.rect);
            let [wx, wy, ww, wh] = indicator_layout.window;
            let [fx, fy, fw, fh] = indicator_layout.frame;
            let [px, py] = indicator_layout.pill;
            let frame = [wx + fx, wy + fy, fw, fh];
            // A child outside its own window can be clipped even when it fits on screen.
            prop_assert!(inside([px, py, PILL.0, PILL.1], ww, wh));
            prop_assert!(inside(indicator_layout.frame, ww, wh));
            prop_assert!(
                inside(indicator_layout.window, screen_w, screen_h),
                "{indicator_layout:?}"
            );
            // The frame still encloses the selected crop, including selections flush with an
            // edge where the border must be clipped inward.
            prop_assert!(frame[0] <= selection[0] + EPS);
            prop_assert!(frame[1] <= selection[1] + EPS);
            prop_assert!(frame[0] + frame[2] + EPS >= selection[0] + selection[2]);
            prop_assert!(frame[1] + frame[3] + EPS >= selection[1] + selection[3]);

            // Layout is monitor-local: moving the same monitor to a negative desktop origin
            // must not move any overlay child.
            let local = MonitorGeometry {
                origin: (0, 0),
                ..monitor
            };
            prop_assert_eq!(
                indicator_layout,
                layout(&Target {
                    monitor: local,
                    ..target
                })
            );
        })
        .check();
    }

    #[tear_pbt::test(runs = 2000)]
    fn pill_avoids_the_recording_area_when_a_vertical_gap_fits() {
        property((target(),), |_cx, (target,)| {
            let l = layout(&target);
            let [_, y, _, h] = target.monitor.to_logical(target.rect);
            let screen_h = (f64::from(target.monitor.size.1) / target.monitor.scale) as f32;
            let top = l.window[1] + l.pill[1];
            if y.max(screen_h - (y + h)) >= PILL.1 + GAP + EPS {
                prop_assert!(
                    top + PILL.1 + GAP <= y + EPS || top >= y + h + GAP - EPS,
                    "control at {top}, selection {y}..{}",
                    y + h
                );
            }
        })
        .check();
    }
}
