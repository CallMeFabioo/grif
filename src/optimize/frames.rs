//! Composite every input patch, even when reducing the frame rate. On opaque
//! recordings only resample and encode the area changed since the last sample.

use std::io::{Read, Write};
use std::sync::atomic::AtomicBool;

use gif::{DisposalMethod, Frame};

use super::{Profile, check_cancel, next_frame};

#[derive(Clone, Copy)]
struct Rect {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Rect {
    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

struct Canvas {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
    dirty: Option<Rect>,
    // A Keep patch cannot erase a previously opaque pixel. When the input
    // needs erasure, output independent full frames cleared between samples.
    clear_between: bool,
}

impl Canvas {
    fn full(&self) -> Rect {
        Rect {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        }
    }

    fn draw(&mut self, frame: &Frame<'_>) {
        let left = usize::from(frame.left);
        for (row, src) in frame
            .buffer
            .chunks_exact(usize::from(frame.width) * 4)
            .enumerate()
        {
            let y = usize::from(frame.top) + row;
            let start = (y * self.width + left) * 4;
            let dst = &mut self.rgba[start..start + src.len()];
            if src == dst {
                continue;
            }
            let mut first = src.len();
            let mut end = 0;
            let (src, _) = src.as_chunks::<4>();
            let (dst, _) = dst.as_chunks_mut::<4>();
            for (x, (pixel, old)) in src.iter().zip(dst).enumerate() {
                if pixel[3] != 0 && pixel != old {
                    *old = *pixel;
                    first = first.min(x);
                    end = x + 1;
                }
            }
            if end > 0 {
                let row = Rect {
                    left: left + first,
                    right: left + end,
                    top: y,
                    bottom: y + 1,
                };
                self.dirty = Some(self.dirty.map_or(row, |r| r.union(row)));
            }
        }
    }

    fn render(
        &self,
        area: Rect,
        w: usize,
        h: usize,
        profile: Profile,
        cancel: &AtomicBool,
    ) -> Result<Frame<'static>, String> {
        // Map dirty bounds outwards. A resampled edge pixel can depend on
        // source pixels outside the changed rectangle.
        let left = area.left * w / self.width;
        let right = (area.right * w).div_ceil(self.width);
        let top = area.top * h / self.height;
        let bottom = (area.bottom * h).div_ceil(self.height);
        let mut pixels = Vec::with_capacity((right - left) * (bottom - top) * 4);
        for y in top..bottom {
            check_cancel(cancel)?;
            if (w, h) == (self.width, self.height) {
                pixels.extend_from_slice(&self.rgba[(y * w + left) * 4..(y * w + right) * 4]);
                continue;
            }
            let rows = y * self.height / h..(y + 1) * self.height / h;
            for x in left..right {
                let cols = x * self.width / w..(x + 1) * self.width / w;
                let mut sum = [0u32; 3];
                let mut opaque = 0;
                for row in rows.clone() {
                    for col in cols.clone() {
                        let i = (row * self.width + col) * 4;
                        if self.rgba[i + 3] != 0 {
                            for (c, value) in sum.iter_mut().enumerate() {
                                *value += u32::from(self.rgba[i + c]);
                            }
                            opaque += 1;
                        }
                    }
                }
                if opaque == 0 {
                    pixels.extend_from_slice(&[0; 4]);
                } else {
                    pixels.extend(sum.map(|v| (v / opaque) as u8));
                    pixels.push(255);
                }
            }
        }
        let (width, height) = ((right - left) as u16, (bottom - top) as u16);
        let mut frame = if profile.levels == 0 {
            Frame::from_rgba_speed(width, height, &mut pixels, 15)
        } else {
            reduce_palette(width, height, &pixels, profile.levels)
        };
        frame.left = left as u16;
        frame.top = top as u16;
        frame.dispose = if self.clear_between {
            DisposalMethod::Background
        } else {
            DisposalMethod::Keep
        };
        Ok(frame)
    }
}

// Use at most 6³ color bins, 32 shades for near-neutral text, and transparency.
// Represent each occupied bin by its actual mean color to preserve flat UI fills.
fn reduce_palette(width: u16, height: u16, pixels: &[u8], levels: u8) -> Frame<'static> {
    let mut bins = [None; 256];
    let mut sums = Vec::<[u64; 4]>::new();
    let mut transparent = None;
    let mut indices = Vec::with_capacity(pixels.len() / 4);
    for p in pixels.as_chunks::<4>().0 {
        let bin = if p[3] == 0 {
            255
        } else if p[0].abs_diff(p[1]).max(p[1].abs_diff(p[2])) < 8 {
            216 + usize::from(p[1] / 8)
        } else {
            let n = usize::from(levels);
            p[..3]
                .iter()
                .fold(0, |i, &v| i * n + (usize::from(v) * (n - 1) + 127) / 255)
        };
        let index = *bins[bin].get_or_insert_with(|| {
            sums.push([0; 4]);
            (sums.len() - 1) as u8
        });
        if p[3] == 0 {
            transparent = Some(index);
        }
        indices.push(index);
        let sum = &mut sums[usize::from(index)];
        for c in 0..3 {
            sum[c] += u64::from(p[c]);
        }
        sum[3] += 1;
    }
    let palette: Vec<_> = sums
        .into_iter()
        .flat_map(|[r, g, b, n]| [r, g, b].map(|v| (v / n) as u8))
        .collect();
    Frame::from_palette_pixels(width, height, indices, palette, transparent)
}

pub(super) fn encode(
    mut decoder: gif::Decoder<impl Read>,
    writer: impl Write,
    profile: Profile,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let width = usize::from(decoder.width());
    let height = usize::from(decoder.height());
    let scale = |n: usize| ((n * profile.percent + 50) / 100).max(1);
    let (w, h) = (scale(width), scale(height));
    let error = |e: gif::EncodingError| format!("Cannot encode GIF: {e}");
    let mut encoder = gif::Encoder::new(writer, w as u16, h as u16, &[]).map_err(error)?;
    encoder.set_repeat(decoder.repeat()).map_err(error)?;
    let mut canvas = Canvas {
        width,
        height,
        rgba: vec![0; width * height * 4],
        dirty: None,
        clear_between: false,
    };
    let mut pending: Option<Frame<'static>> = None;
    let mut count = 0;
    let mut next = next_frame(&mut decoder, &mut count, cancel)?;
    while let Some(frame) = next {
        let (delay, dispose) = (frame.delay, frame.dispose);
        let saved = (dispose == DisposalMethod::Previous).then(|| canvas.rgba.clone());
        canvas.draw(frame);
        let erases = matches!(
            dispose,
            DisposalMethod::Background | DisposalMethod::Previous
        );
        if erases || (count == 1 && canvas.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 0)) {
            canvas.clear_between = true;
        }
        let bounds = (frame.left, frame.top, frame.width, frame.height);
        next = next_frame(&mut decoder, &mut count, cancel)?;
        let mut sample = true;
        if let Some(last) = &mut pending {
            // Never drop the final state or shift a long pause onto an earlier frame.
            let skip =
                last.delay < profile.min_delay && delay < profile.min_delay && next.is_some();
            if !erases
                && (skip || canvas.dirty.is_none() && !canvas.clear_between)
                && let Some(merged) = last.delay.checked_add(delay)
            {
                last.delay = merged;
                sample = false;
            } else {
                encoder.write_frame(last).map_err(error)?;
            }
        }
        if sample {
            let area = if pending.is_none() || canvas.clear_between {
                canvas.full()
            } else {
                canvas.dirty.unwrap_or_else(|| canvas.full())
            };
            let mut current = canvas.render(area, w, h, profile, cancel)?;
            current.delay = delay;
            pending = Some(current);
            canvas.dirty = None;
        }
        if let Some(previous) = saved {
            canvas.rgba = previous;
        } else if dispose == DisposalMethod::Background {
            let (x, y, fw, fh) = bounds;
            for row in usize::from(y)..usize::from(y) + usize::from(fh) {
                let start = (row * width + usize::from(x)) * 4;
                canvas.rgba[start..start + usize::from(fw) * 4].fill(0);
            }
        }
    }
    if let Some(last) = pending {
        encoder.write_frame(&last).map_err(error)?;
    }
    encoder.into_inner().map_err(error)?;
    Ok(())
}
