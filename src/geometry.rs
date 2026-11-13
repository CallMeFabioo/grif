//! Coordinate spaces for the selection.
//!
//! - [`LogicalPoint`]: logical points of the UI, local to the selector window.
//! - [`DesktopRect`]: global physical desktop pixels (origins may be negative).
//! - [`MonitorRect`]: physical pixels local to the captured monitor (origin 0,0).

/// Point in logical points, relative to the top-left corner of the selector window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogicalPoint {
    pub x: f32,
    pub y: f32,
}

/// Rectangle in global physical desktop pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// Rectangle in physical pixels local to the monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl MonitorRect {
    pub fn right(&self) -> u32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> u32 {
        self.y + self.h
    }
}

/// Monitor where the selection happens: global physical origin, physical size, and scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorGeometry {
    pub origin: (i32, i32),
    pub size: (u32, u32),
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionError {
    /// Empty area (or smaller than the minimum) after normalizing and clamping to the monitor.
    Empty,
    /// Area larger than the configured limit.
    TooLarge { w: u32, h: u32, max: (u32, u32) },
}

impl std::fmt::Display for SelectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "the selection is empty"),
            Self::TooLarge { w, h, max } => {
                write!(
                    f,
                    "the selection {w}×{h} exceeds the limit {}×{}",
                    max.0, max.1
                )
            }
        }
    }
}

/// Smallest accepted side, in physical pixels.
pub const MIN_SIDE: u32 = 8;

impl MonitorGeometry {
    /// Converts a drag in logical points local to the window covering the monitor
    /// into a rectangle in physical pixels local to the monitor.
    ///
    /// Normalizes any drag direction, clamps to the monitor bounds, and rejects empty areas.
    /// Scale is applied only to local offsets, never to the monitor's global origin.
    pub fn selection(
        &self,
        a: LogicalPoint,
        b: LogicalPoint,
        max: (u32, u32),
    ) -> Result<MonitorRect, SelectionError> {
        let s = self.scale.max(0.01);
        let to_px = |v: f32| f64::from(v) * s;
        let (x0, x1) = (to_px(a.x.min(b.x)), to_px(a.x.max(b.x)));
        let (y0, y1) = (to_px(a.y.min(b.y)), to_px(a.y.max(b.y)));
        let clamp = |v: f64, hi: u32| v.round().clamp(0.0, f64::from(hi)) as u32;
        let (x0, x1) = (clamp(x0, self.size.0), clamp(x1, self.size.0));
        let (y0, y1) = (clamp(y0, self.size.1), clamp(y1, self.size.1));
        let (w, h) = (x1 - x0, y1 - y0);
        if w < MIN_SIDE || h < MIN_SIDE {
            return Err(SelectionError::Empty);
        }
        if w > max.0 || h > max.1 {
            return Err(SelectionError::TooLarge { w, h, max });
        }
        Ok(MonitorRect { x: x0, y: y0, w, h })
    }

    /// Converts a rectangle local to the monitor into global physical desktop pixels.
    pub fn to_desktop(&self, r: MonitorRect) -> DesktopRect {
        DesktopRect {
            x: self.origin.0 + r.x as i32,
            y: self.origin.1 + r.y as i32,
            w: r.w,
            h: r.h,
        }
    }

    /// Converts a rectangle local to the monitor into logical points local to the window covering it.
    pub fn to_logical(&self, r: MonitorRect) -> [f32; 4] {
        let s = self.scale.max(0.01);
        let f = |v: u32| (f64::from(v) / s) as f32;
        [f(r.x), f(r.y), f(r.w), f(r.h)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: (u32, u32) = (1920, 1200);

    fn p(x: f32, y: f32) -> LogicalPoint {
        LogicalPoint { x, y }
    }

    fn mon(origin: (i32, i32), size: (u32, u32), scale: f64) -> MonitorGeometry {
        MonitorGeometry {
            origin,
            size,
            scale,
        }
    }

    #[test]
    fn drag_in_any_direction_produces_the_same_rectangle() {
        let m = mon((0, 0), (1920, 1080), 1.0);
        let want = MonitorRect {
            x: 100,
            y: 50,
            w: 200,
            h: 150,
        };
        for (a, b) in [
            (p(100.0, 50.0), p(300.0, 200.0)),
            (p(300.0, 200.0), p(100.0, 50.0)),
            (p(300.0, 50.0), p(100.0, 200.0)),
            (p(100.0, 200.0), p(300.0, 50.0)),
        ] {
            assert_eq!(m.selection(a, b, MAX), Ok(want));
        }
    }

    #[test]
    fn fractional_scale_only_affects_the_local_offset() {
        // Secondary monitor to the left and above, 150%.
        let m = mon((-2880, -200), (2880, 1620), 1.5);
        let r = m.selection(p(10.0, 20.0), p(110.0, 70.0), MAX).unwrap();
        assert_eq!(
            r,
            MonitorRect {
                x: 15,
                y: 30,
                w: 150,
                h: 75
            }
        );
        assert_eq!(
            m.to_desktop(r),
            DesktopRect {
                x: -2865,
                y: -170,
                w: 150,
                h: 75
            }
        );
        let l = m.to_logical(r);
        assert_eq!(l, [10.0, 20.0, 100.0, 50.0]);
    }

    #[test]
    fn common_scales_round_to_integer_pixels() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let m = mon((0, 0), (3840, 2160), scale);
            let r = m
                .selection(p(33.3, 17.7), p(233.3, 117.7), (4000, 4000))
                .unwrap();
            let expect_w = ((233.3f64 * scale).round() - (33.3f64 * scale).round()) as u32;
            assert_eq!(r.w, expect_w, "escala {scale}");
            assert!(r.right() <= 3840 && r.bottom() <= 2160);
        }
    }

    #[test]
    fn selection_is_limited_to_monitor_bounds() {
        let m = mon((1920, 0), (1280, 720), 1.0);
        let r = m
            .selection(p(-50.0, -50.0), p(5000.0, 5000.0), MAX)
            .unwrap();
        assert_eq!(
            r,
            MonitorRect {
                x: 0,
                y: 0,
                w: 1280,
                h: 720
            }
        );
        assert_eq!(m.to_desktop(r).x, 1920);
    }

    #[test]
    fn empty_or_tiny_area_is_rejected() {
        let m = mon((0, 0), (1920, 1080), 1.0);
        assert_eq!(
            m.selection(p(10.0, 10.0), p(10.0, 10.0), MAX),
            Err(SelectionError::Empty)
        );
        assert_eq!(
            m.selection(p(10.0, 10.0), p(500.0, 12.0), MAX),
            Err(SelectionError::Empty)
        );
        // Entirely outside the monitor.
        assert_eq!(
            m.selection(p(-100.0, -100.0), p(-10.0, -10.0), MAX),
            Err(SelectionError::Empty)
        );
    }

    #[test]
    fn area_above_limit_is_rejected() {
        let m = mon((0, 0), (3840, 2160), 1.0);
        assert!(matches!(
            m.selection(p(0.0, 0.0), p(3000.0, 100.0), MAX),
            Err(SelectionError::TooLarge { w: 3000, .. })
        ));
    }
}
