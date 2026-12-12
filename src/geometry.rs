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
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MonitorRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl MonitorRect {
    pub(crate) fn between((ax, ay): (u32, u32), (bx, by): (u32, u32)) -> Self {
        Self {
            x: ax.min(bx),
            y: ay.min(by),
            w: ax.abs_diff(bx),
            h: ay.abs_diff(by),
        }
    }

    /// Also safe for untrusted coordinates loaded from disk.
    pub(crate) fn fits(self, (w, h): (u32, u32)) -> bool {
        self.w > 0
            && self.h > 0
            && self.x.checked_add(self.w).is_some_and(|end| end <= w)
            && self.y.checked_add(self.h).is_some_and(|end| end <= h)
    }

    pub(crate) fn validate_size(self, max: (u32, u32)) -> Result<Self, SelectionError> {
        let Self { w, h, .. } = self;
        if w < MIN_SIDE || h < MIN_SIDE {
            return Err(SelectionError::Empty);
        }
        if w > max.0 || h > max.1 {
            return Err(SelectionError::TooLarge { w, h, max });
        }
        Ok(self)
    }

    pub fn right(&self) -> u32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> u32 {
        self.y + self.h
    }
}

/// Monitor where the selection happens: global physical origin, physical size, and scale.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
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

/// A crop and every one of its redactions must be valid before capture can start.
/// Never drop or clip an invalid mask while reloading a favorite.
pub const MAX_MASKS: usize = 32;

pub(crate) fn validate_masks(rect: MonitorRect, masks: &[MonitorRect]) -> Result<(), String> {
    if masks.len() > MAX_MASKS || !masks.iter().all(|m| m.fits((rect.w, rect.h))) {
        return Err("Keep all masks inside the selection or undo them first.".into());
    }
    Ok(())
}

impl MonitorGeometry {
    pub(crate) fn pixel(&self, p: LogicalPoint) -> (u32, u32) {
        let px = |v: f32, hi: u32| ((f64::from(v) * self.scale.max(0.01)).round() as u32).min(hi);
        (px(p.x, self.size.0), px(p.y, self.size.1))
    }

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
        MonitorRect::between(self.pixel(a), self.pixel(b)).validate_size(max)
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

/// Properties over every monitor placement, scale from 100% to 200% and drag (tear-pbt): the
/// unit tests above pin a few examples, these check the coordinate rules across the whole range.
#[cfg(test)]
mod properties {
    use super::*;
    use tear_pbt::prelude::*;

    /// A monitor anywhere on the desktop (negative origins included), 16 px to 8K, 100%-200%.
    fn monitor() -> Gen<MonitorGeometry> {
        r#gen::tuple((
            r#gen::i32_range(-16_000..=16_000),
            r#gen::i32_range(-9_000..=9_000),
            r#gen::u32_range(16..=7680),
            r#gen::u32_range(16..=4320),
            r#gen::f64_range(1.0..=2.0),
        ))
        .map(|(x, y, w, h, scale)| MonitorGeometry {
            origin: (x, y),
            size: (w, h),
            scale,
        })
    }

    /// A drag endpoint as a fraction of the window, a little past its edges on every side.
    fn fraction() -> Gen<(f64, f64)> {
        r#gen::tuple((r#gen::f64_range(-0.2..=1.2), r#gen::f64_range(-0.2..=1.2)))
    }

    fn point(m: &MonitorGeometry, (fx, fy): (f64, f64)) -> LogicalPoint {
        LogicalPoint {
            x: (fx * f64::from(m.size.0) / m.scale) as f32,
            y: (fy * f64::from(m.size.1) / m.scale) as f32,
        }
    }

    /// The drag's extent on one axis in physical pixels, clamped to the monitor (unrounded).
    fn extent(a: f32, b: f32, scale: f64, size: u32) -> (f64, f64) {
        let px = |v: f32| (f64::from(v) * scale).clamp(0.0, f64::from(size));
        (px(a.min(b)), px(a.max(b)))
    }

    #[tear_pbt::test(runs = 2000)]
    fn any_drag_gives_one_rectangle_inside_the_monitor() {
        let max = r#gen::tuple((r#gen::u32_range(8..=8000), r#gen::u32_range(8..=8000)));
        property(
            (monitor(), fraction(), fraction(), max),
            |_cx, (m, fa, fb, max)| {
                let (a, b) = (point(&m, fa), point(&m, fb));
                let r = m.selection(a, b, max);
                // Every drag direction gives the same result.
                let c = LogicalPoint { x: a.x, y: b.y };
                let d = LogicalPoint { x: b.x, y: a.y };
                prop_assert_eq!(m.selection(b, a, max), r);
                prop_assert_eq!(m.selection(c, d, max), r);
                prop_assert_eq!(m.selection(d, c, max), r);

                let (x0, x1) = extent(a.x, b.x, m.scale, m.size.0);
                let (y0, y1) = extent(a.y, b.y, m.scale, m.size.1);
                match r {
                    Ok(r) => {
                        // Inside the monitor, at least the minimum, within the limit.
                        prop_assert!(r.right() <= m.size.0 && r.bottom() <= m.size.1, "{r:?}");
                        prop_assert!(r.w >= MIN_SIDE && r.h >= MIN_SIDE, "{r:?}");
                        prop_assert!(r.w <= max.0 && r.h <= max.1, "{r:?}");
                        // The drag rounded to whole pixels: each edge within half a pixel.
                        let near = |px: u32, want: f64| (f64::from(px) - want).abs() <= 0.5 + 1e-6;
                        prop_assert!(near(r.x, x0) && near(r.right(), x1), "{r:?} vs {x0}..{x1}");
                        prop_assert!(near(r.y, y0) && near(r.bottom(), y1), "{r:?} vs {y0}..{y1}");
                        // The global origin is added as is, never scaled.
                        let g = m.to_desktop(r);
                        prop_assert_eq!(
                            (i64::from(g.x), i64::from(g.y), g.w, g.h),
                            (
                                i64::from(m.origin.0) + i64::from(r.x),
                                i64::from(m.origin.1) + i64::from(r.y),
                                r.w,
                                r.h
                            )
                        );
                    }
                    // Empty only when the clamped drag is under the minimum (give or take rounding).
                    Err(SelectionError::Empty) => {
                        prop_assert!(
                            x1 - x0 < f64::from(MIN_SIDE) + 1.0
                                || y1 - y0 < f64::from(MIN_SIDE) + 1.0
                        )
                    }
                    Err(SelectionError::TooLarge { w, h, .. }) => {
                        prop_assert!(w > max.0 || h > max.1);
                        prop_assert!(w >= MIN_SIDE && h >= MIN_SIDE);
                    }
                }
            },
        )
        .check();
    }

    #[tear_pbt::test(runs = 2000)]
    fn a_rectangle_drawn_in_logical_points_selects_the_same_pixels() {
        let rect = r#gen::tuple((
            r#gen::f64_range(0.0..=1.0),
            r#gen::f64_range(0.0..=1.0),
            r#gen::f64_range(0.0..=1.0),
            r#gen::f64_range(0.0..=1.0),
        ));
        property((monitor(), rect), |_cx, (m, (fx, fy, fw, fh))| {
            let (mw, mh) = m.size;
            let w = MIN_SIDE + ((f64::from(mw - MIN_SIDE)) * fw) as u32;
            let h = MIN_SIDE + ((f64::from(mh - MIN_SIDE)) * fh) as u32;
            let x = ((f64::from(mw - w)) * fx) as u32;
            let y = ((f64::from(mh - h)) * fy) as u32;
            let r = MonitorRect { x, y, w, h };
            // What the selector draws for r, dragged again, is r.
            let [lx, ly, lw, lh] = m.to_logical(r);
            let a = LogicalPoint { x: lx, y: ly };
            let b = LogicalPoint {
                x: lx + lw,
                y: ly + lh,
            };
            prop_assert_eq!(m.selection(a, b, (u32::MAX, u32::MAX)), Ok(r));
        })
        .check();
    }
}
