use super::{Duration, Point, RgbaFrame};

#[derive(Default)]
pub(super) struct Zoom {
    motion: Option<Motion>,
    columns: Vec<usize>,
    row: Vec<[u8; 4]>,
}

struct Motion {
    start: Duration,
    from: View,
    target: Point,
}

#[derive(Clone, Copy, Default)]
pub(super) struct View {
    focus: (f32, f32),
    /// Fraction of the distance from an output pixel to the focus to sample.
    inset: f32,
}

impl View {
    pub fn project(self, (x, y): Point) -> Point {
        let screen = |pos: i32, center: f32| {
            (center + (pos as f32 - center) / (1.0 - self.inset)).round() as i32
        };
        (screen(x, self.focus.0), screen(y, self.focus.1))
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Zoom {
    pub fn focus(&mut self, target: Point, now: Duration) {
        self.motion = Some(Motion {
            start: now,
            from: self.view(now),
            target,
        });
    }

    fn view(&self, now: Duration) -> View {
        let Some(motion) = &self.motion else {
            return View::default();
        };
        let age = now.saturating_sub(motion.start).as_secs_f32();
        let enter = ease(age / 0.25);
        let exit = ease((age - 0.9) / 0.4);
        let from = motion.from;
        // Retarget a running zoom from its current position without jumping.
        let pan = |old: f32, new: i32| {
            if from.inset == 0.0 {
                new as f32
            } else {
                old + (new as f32 - old) * enter
            }
        };
        View {
            focus: (
                pan(from.focus.0, motion.target.0),
                pan(from.focus.1, motion.target.1),
            ),
            inset: (from.inset + (0.3 - from.inset) * enter) * (1.0 - exit),
        }
    }

    pub fn apply(&mut self, frame: &mut RgbaFrame, now: Duration) -> View {
        let view = self.view(now);
        if view.inset == 0.0 {
            return view;
        }
        let (w, h) = (frame.width as usize, frame.height as usize);
        let source = |pixel: usize, center: f32| {
            (pixel as f32 + (center - pixel as f32) * view.inset).round() as usize
        };
        self.columns.clear();
        self.columns.extend((0..w).map(|x| source(x, view.focus.0)));
        self.row.resize(w, [0; 4]);
        let pixels = frame.data.as_chunks_mut::<4>().0;
        // Each source lies between the output pixel and the focus. Walk both
        // edges inward so a write never destroys a row still needed as input.
        let pivot = view.focus.1.round() as usize;
        for y in (0..pivot).chain((pivot..h).rev()) {
            let start = source(y, view.focus.1) * w;
            self.row.copy_from_slice(&pixels[start..start + w]);
            for (dst, &x) in pixels[y * w..(y + 1) * w].iter_mut().zip(&self.columns) {
                *dst = self.row[x];
            }
        }
        view
    }
}
