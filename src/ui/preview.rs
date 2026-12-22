//! Animated GIF preview in the result window.
//!
//! Decodes the published file on a dedicated thread, shrinks each frame to fit the
//! preview, and keeps everything within a byte budget: if it does not fit, merges
//! neighboring frames (summing durations), so the preview always plays in real GIF time.
//! Playback writes to a `rune::Pixels`, which wakes only the window showing it.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Largest preview in pixels (the window area at 150% fits in this).
pub const MAX_PX: (u32, u32) = (640, 360);
/// Maximum memory for the reduced frames.
pub const BUDGET: usize = 48 << 20;
// A file reopened from history may have changed since Grif wrote it.
const MAX_CANVAS: u32 = 7680 * 4320;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GifInfo {
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    /// Total duration in centiseconds.
    pub total_cs: u32,
    pub bytes: u64,
}

pub struct Preview {
    pub info: GifInfo,
    repeat: gif::Repeat,
    pub width: u32,
    pub height: u32,
    /// Reduced RGBA frames and how long each lasts (centiseconds).
    pub frames: Vec<(Vec<u8>, u32)>,
}

/// Size that fits in `max` preserving aspect ratio, without upscaling.
pub fn fit(w: u32, h: u32, max: (u32, u32)) -> (u32, u32) {
    let s = (f64::from(max.0) / f64::from(w))
        .min(f64::from(max.1) / f64::from(h))
        .min(1.0);
    (
        ((f64::from(w) * s).round() as u32).max(1),
        ((f64::from(h) * s).round() as u32).max(1),
    )
}

/// Area-average reduction (each output pixel is the average of the source block).
pub fn downscale(src: &[u8], w: u32, h: u32, ow: u32, oh: u32) -> Vec<u8> {
    if (w, h) == (ow, oh) {
        return src.to_vec();
    }
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    reduce(src, (w, h), &mut out, (ow, oh), Area::full(w, h));
    out
}

/// Non-empty pixel rectangle; the right and bottom edges are exclusive.
#[derive(Clone, Copy)]
struct Area {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl Area {
    fn full(w: u32, h: u32) -> Self {
        Self {
            x0: 0,
            y0: 0,
            x1: w,
            y1: h,
        }
    }
}

/// Bounds of both areas; `None` is empty.
fn union(a: Option<Area>, b: Option<Area>) -> Option<Area> {
    match (a, b) {
        (Some(a), Some(b)) => Some(Area {
            x0: a.x0.min(b.x0),
            y0: a.y0.min(b.y0),
            x1: a.x1.max(b.x1),
            y1: a.y1.max(b.y1),
        }),
        _ => a.or(b),
    }
}

/// Updates the pixels of `out` whose source block touches `dirty`, keeping the rest.
/// A partial `dirty` requires that `out` is not larger than `src` on either axis.
fn reduce(src: &[u8], (w, h): (u32, u32), out: &mut [u8], (ow, oh): (u32, u32), dirty: Area) {
    if (w, h) == (ow, oh) {
        for y in dirty.y0..dirty.y1 {
            let row = (y * w + dirty.x0) as usize * 4..(y * w + dirty.x1) as usize * 4;
            out[row.clone()].copy_from_slice(&src[row]);
        }
        return;
    }
    // Rounded outwards: averaging one cell too many is harmless, missing one is not.
    for oy in dirty.y0 * oh / h..(dirty.y1 * oh).div_ceil(h).min(oh) {
        let y0 = oy * h / oh;
        let y1 = ((oy + 1) * h / oh).max(y0 + 1).min(h);
        for ox in dirty.x0 * ow / w..(dirty.x1 * ow).div_ceil(w).min(ow) {
            let x0 = ox * w / ow;
            let x1 = ((ox + 1) * w / ow).max(x0 + 1).min(w);
            let mut acc = [0u32; 4];
            for y in y0..y1 {
                let row = (y * w) as usize * 4;
                let block = &src[row + x0 as usize * 4..row + x1 as usize * 4];
                for px in block.as_chunks::<4>().0 {
                    for c in 0..4 {
                        acc[c] += u32::from(px[c]);
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((oy * ow + ox) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / n) as u8;
            }
        }
    }
}

/// Draws the opaque pixels of a frame onto `area` of a canvas `w` pixels wide.
/// Returns the bounds of the pixels that changed.
fn composite(
    canvas: &mut [u8],
    w: u32,
    frame: &[u8],
    frame_row: usize,
    area: Area,
) -> Option<Area> {
    let len = (area.x1 - area.x0) as usize * 4;
    let mut changed = None;
    for (y, src) in (area.y0..area.y1).zip(frame.chunks_exact(frame_row)) {
        let at = (y * w + area.x0) as usize * 4;
        let (dst, src) = (&mut canvas[at..at + len], &src[..len]);
        if dst == src {
            continue;
        }
        let (mut x0, mut x1) = (area.x1, area.x0);
        let pixels = dst
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0);
        for (x, (d, s)) in (area.x0..).zip(pixels) {
            if s[3] != 0 && d != s {
                *d = *s;
                x0 = x0.min(x);
                x1 = x + 1;
            }
        }
        if x0 < x1 {
            let row = Area {
                x0,
                y0: y,
                x1,
                y1: y + 1,
            };
            changed = union(changed, Some(row));
        }
    }
    changed
}

/// Decodes `path`, compositing frames (Keep/Background/Previous disposal).
/// `first` receives the first reduced frame as soon as it exists, so the window does not wait for the rest.
pub fn decode(
    path: &Path,
    max: (u32, u32),
    budget: usize,
    stop: &AtomicBool,
    mut first: impl FnMut(u32, u32, &[u8]),
) -> Result<Preview, String> {
    let bytes = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    opts.check_frame_consistency(true);
    let mut dec = opts
        .read_info(BufReader::new(file))
        .map_err(|e| e.to_string())?;
    let (w, h) = (u32::from(dec.width()), u32::from(dec.height()));
    if w == 0 || h == 0 || w * h > MAX_CANVAS {
        return Err("Invalid or oversized GIF canvas".into());
    }
    let (ow, oh) = fit(w, h, max);
    let per_frame = (ow * oh * 4) as usize;
    let cap = (budget / per_frame.max(1)).max(1);
    let mut canvas = vec![0u8; (w * h * 4) as usize];
    // The reduced canvas is kept between frames; `dirty` is the canvas area it does not reflect yet.
    let mut small = vec![0u8; per_frame];
    let mut dirty = Some(Area::full(w, h));
    let mut frames: Vec<(Vec<u8>, u32)> = Vec::new();
    let (mut count, mut total_cs) = (0u32, 0u32);
    // When over budget, keeps one every `stride` frames and sums durations.
    let mut stride = 1usize;
    while let Some(frame) = dec.read_next_frame().map_err(|e| e.to_string())? {
        if stop.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let (fx, fy) = (u32::from(frame.left), u32::from(frame.top));
        let (fw, fh) = (u32::from(frame.width), u32::from(frame.height));
        // The frame's area, clipped to the canvas.
        let area = (fx < w && fy < h && fw > 0 && fh > 0).then(|| Area {
            x0: fx,
            y0: fy,
            x1: (fx + fw).min(w),
            y1: (fy + fh).min(h),
        });
        let saved = (frame.dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
        let changed =
            area.and_then(|area| composite(&mut canvas, w, &frame.buffer, fw as usize * 4, area));
        dirty = union(dirty, changed);
        let delay = u32::from(frame.delay).max(1);
        total_cs = total_cs.checked_add(delay).ok_or("GIF is too long")?;
        if (count as usize).is_multiple_of(stride) {
            if let Some(area) = dirty.take() {
                reduce(&canvas, (w, h), &mut small, (ow, oh), area);
            }
            if count == 0 {
                first(ow, oh, &small);
            }
            frames.push((small.clone(), delay));
        } else if let Some(last) = frames.last_mut() {
            last.1 += delay;
        }
        count += 1;
        if frames.len() > cap {
            // Merges pairs: half the frames, same total duration.
            let mut merged = Vec::with_capacity(frames.len() / 2 + 1);
            let mut it = frames.into_iter();
            while let Some((px, d)) = it.next() {
                let extra = it.next().map_or(0, |(_, d2)| d2);
                merged.push((px, d + extra));
            }
            frames = merged;
            stride *= 2;
        }
        // Disposal alters the canvas too, so the next reduced frame must include it.
        match frame.dispose {
            gif::DisposalMethod::Background => {
                if let Some(area) = area {
                    for y in area.y0..area.y1 {
                        let row = (y * w + area.x0) as usize * 4..(y * w + area.x1) as usize * 4;
                        canvas[row].fill(0);
                    }
                }
                dirty = union(dirty, area);
            }
            gif::DisposalMethod::Previous => {
                if let Some(saved) = saved {
                    canvas = saved;
                    dirty = union(dirty, changed);
                }
            }
            _ => {}
        }
    }
    if frames.is_empty() {
        return Err("GIF contains no frames".into());
    }
    Ok(Preview {
        repeat: dec.repeat(),
        info: GifInfo {
            width: w,
            height: h,
            frames: count,
            total_cs,
            bytes,
        },
        width: ow,
        height: oh,
        frames,
    })
}

/// One playback controller per file. A new seek replaces any pending request.
/// Pausing on a frame or reaching a finite loop count consumes no CPU.
#[derive(Default)]
pub struct Playback {
    pub(crate) stop: AtomicBool,
    position: Mutex<Option<u64>>,
    changed: Condvar,
}

impl Playback {
    pub fn seek(&self, at: Option<u64>) {
        *self.position.lock().unwrap() = at;
        self.changed.notify_all();
    }

    pub fn close(&self) {
        let _guard = self.position.lock().unwrap();
        self.stop.store(true, Ordering::Relaxed);
        self.changed.notify_all();
    }

    pub fn position(&self) -> Option<u64> {
        *self.position.lock().unwrap()
    }

    fn wait(&self, current: Option<u64>, timeout: Option<Duration>) {
        let position = self.position.lock().unwrap();
        let unchanged =
            |value: &mut Option<u64>| *value == current && !self.stop.load(Ordering::Relaxed);
        if let Some(delay) = timeout {
            let _result = self
                .changed
                .wait_timeout_while(position, delay, unchanged)
                .unwrap();
        } else {
            let _guard = self.changed.wait_while(position, unchanged).unwrap();
        }
    }
}

impl Preview {
    fn seek_frame(&self, path: &Path, cs: u64, control: &Playback) -> Option<Vec<u8>> {
        if self.frames.len() != self.info.frames as usize && cs > 0 {
            let frame = crate::edit::frame_at(path, cs, || {
                control.stop.load(Ordering::Relaxed) || control.position() != Some(cs)
            })
            .ok()?;
            return Some(downscale(
                &frame.data,
                frame.width,
                frame.height,
                self.width,
                self.height,
            ));
        }
        let mut end = 0u64;
        self.frames.iter().find_map(|(data, delay)| {
            end += u64::from(*delay);
            (cs < end).then(|| data.clone())
        })
    }
}

pub fn play(preview: Preview, path: &Path, pixels: rune::Pixels, control: Arc<Playback>) {
    let (w, h) = (preview.width, preview.height);
    if preview.info.frames == 1 {
        pixels.set(w, h, preview.frames[0].0.clone());
        return;
    }
    let (mut index, mut completed) = (0, 0u64);
    while !control.stop.load(Ordering::Relaxed) {
        if let Some(at) = control.position() {
            if let Some(px) = preview.seek_frame(path, at, &control)
                && control.position() == Some(at)
            {
                pixels.set(w, h, px);
            }
            control.wait(Some(at), None);
            index = 0;
            completed = 0;
            continue;
        }
        if let gif::Repeat::Finite(n) = preview.repeat
            && completed > u64::from(n)
        {
            control.wait(None, None);
            continue;
        }
        let (px, delay) = &preview.frames[index];
        pixels.set(w, h, px.clone());
        control.wait(None, Some(Duration::from_millis(u64::from(*delay) * 10)));
        index += 1;
        if index == preview.frames.len() {
            index = 0;
            completed += 1;
        }
    }
}

/// Decimal units match the maximum file size used by the exporter.
pub fn human_bytes(b: u64) -> String {
    if b >= 1_000_000 {
        format!("{:.2} MB", b as f64 / 1_000_000.0)
    } else {
        format!("{} KB", b.div_ceil(1000))
    }
}

/// "5.8 s", "1 min 04 s".
pub fn human_duration(cs: u32) -> String {
    let secs = f64::from(cs) / 100.0;
    if secs < 60.0 {
        format!("{secs:.1} s")
    } else {
        let s = (secs.round()) as u32;
        format!("{} min {:02} s", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::{EncoderWorker, RgbaFrame};
    use crate::timeline::Timed;

    fn solid(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        (0..w * h)
            .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
            .collect()
    }

    fn write_gif(dir: &Path, w: u32, h: u32, frames: &[([u8; 3], u32)]) -> std::path::PathBuf {
        let path = dir.join("p.gif");
        let file = File::create(&path).unwrap();
        let mut enc = gif::Encoder::new(file, w as u16, h as u16, &[]).unwrap();
        enc.set_repeat(gif::Repeat::Infinite).unwrap();
        for (rgb, cs) in frames {
            let mut px = solid(w, h, *rgb);
            let mut f = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut px, 10);
            f.delay = *cs as u16;
            enc.write_frame(&f).unwrap();
        }
        path
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("grif-preview-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn downscaling_preserves_aspect_ratio_without_upscaling() {
        assert_eq!(fit(1920, 1080, (640, 360)), (640, 360));
        assert_eq!(fit(500, 1000, (640, 360)), (180, 360));
        assert_eq!(fit(100, 50, (640, 360)), (100, 50));
    }

    #[test]
    fn area_average_preserves_solid_color() {
        let src = solid(10, 10, [200, 10, 30]);
        let out = downscale(&src, 10, 10, 3, 3);
        assert!(out.chunks(4).all(|p| p == [200, 10, 30, 255]));
    }

    #[test]
    fn area_average_uses_uneven_blocks() {
        let src: Vec<u8> = [10, 20, 30, 40, 50].iter().flat_map(|&v| [v; 4]).collect();
        assert_eq!(
            downscale(&src, 5, 1, 2, 1),
            [15, 15, 15, 15, 40, 40, 40, 40]
        );
    }

    /// Color of palette entry `i`; entry 0 is the transparent one.
    fn color(i: u8) -> [u8; 3] {
        [i.wrapping_mul(53), i.wrapping_mul(97), i.wrapping_mul(151)]
    }

    /// A frame at `(left, top, width, height)` with palette indices from `index`.
    fn patch(
        (left, top, width, height): (u16, u16, u16, u16),
        dispose: gif::DisposalMethod,
        mut index: impl FnMut(u16, u16) -> u8,
    ) -> gif::Frame<'static> {
        let pixels: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| index(x, y))
            .collect();
        gif::Frame {
            left,
            top,
            width,
            height,
            dispose,
            delay: 2 + (left + top) % 5,
            transparent: Some(0),
            buffer: pixels.into(),
            ..Default::default()
        }
    }

    fn background(w: u16, h: u16) -> gif::Frame<'static> {
        patch((0, 0, w, h), gif::DisposalMethod::Keep, |x, y| {
            1 + ((x * 3 + y * 7) % 15) as u8
        })
    }

    /// A 2×2 change that visits a different place on each step.
    fn dot(w: u16, h: u16, step: u16) -> gif::Frame<'static> {
        let rect = (step * 13 % (w - 1), step * 7 % (h - 1), 2, 2);
        patch(rect, gif::DisposalMethod::Keep, |_, _| {
            1 + (step % 15) as u8
        })
    }

    /// Full composition and full `downscale` of every frame, reusing nothing between frames.
    fn reference(
        (w, h): (u16, u16),
        frames: &[gif::Frame<'static>],
        (ow, oh): (u32, u32),
    ) -> Vec<(Vec<u8>, u32)> {
        let (w, h) = (usize::from(w), usize::from(h));
        let mut canvas = vec![[0u8; 4]; w * h];
        let mut out = Vec::new();
        for f in frames {
            let before = canvas.clone();
            let (left, top) = (usize::from(f.left), usize::from(f.top));
            let (fw, fh) = (usize::from(f.width), usize::from(f.height));
            for y in 0..fh {
                for x in 0..fw {
                    let i = f.buffer[y * fw + x];
                    if i != 0 {
                        let [r, g, b] = color(i);
                        canvas[(top + y) * w + left + x] = [r, g, b, 255];
                    }
                }
            }
            let small = downscale(canvas.as_flattened(), w as u32, h as u32, ow, oh);
            out.push((small, u32::from(f.delay).max(1)));
            match f.dispose {
                gif::DisposalMethod::Background => {
                    for row in canvas.chunks_mut(w).skip(top).take(fh) {
                        row[left..left + fw].fill([0; 4]);
                    }
                }
                gif::DisposalMethod::Previous => canvas = before,
                _ => {}
            }
        }
        out
    }

    /// Every preview frame must equal the reference frame shown at the same moment.
    /// `capacity` is the number of reduced frames the budget holds.
    fn assert_matches_reference(
        name: &str,
        size: (u16, u16),
        frames: &[gif::Frame<'static>],
        max: (u32, u32),
        capacity: usize,
    ) {
        let dir = tmp(name);
        let path = dir.join("r.gif");
        let palette: Vec<u8> = (0..16).flat_map(color).collect();
        let mut enc =
            gif::Encoder::new(File::create(&path).unwrap(), size.0, size.1, &palette).unwrap();
        for frame in frames {
            enc.write_frame(frame).unwrap();
        }
        drop(enc);
        let (ow, oh) = fit(u32::from(size.0), u32::from(size.1), max);
        let mut first = Vec::new();
        let p = decode(
            &path,
            max,
            capacity.saturating_mul((ow * oh * 4) as usize),
            &AtomicBool::new(false),
            |_, _, px| first = px.to_vec(),
        )
        .unwrap();
        assert_eq!((p.width, p.height), (ow, oh), "{name}");
        let expected = reference(size, frames, (ow, oh));
        assert_eq!(first, expected[0].0, "{name}: first frame");
        assert!(p.frames.len() <= capacity.saturating_add(1), "{name}");
        let mut next = 0;
        for (data, delay) in &p.frames {
            assert_eq!(data, &expected[next].0, "{name}: source frame {next}");
            let mut left = *delay;
            while left > 0 {
                left = left.checked_sub(expected[next].1).expect("split frame");
                next += 1;
            }
        }
        assert_eq!(next, expected.len(), "{name}: total duration");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tiny_moving_changes_match_full_reduction() {
        let mut frames = vec![background(64, 48)];
        frames.extend((0..30).map(|i| dot(64, 48, i)));
        // Redrawing the same pixels changes nothing.
        frames.push(dot(64, 48, 29));
        assert_matches_reference("tiny", (64, 48), &frames, (20, 15), usize::MAX);
    }

    #[test]
    fn non_integer_ratio_matches_at_edges() {
        let (w, h) = (101, 67);
        assert_eq!(fit(101, 67, (40, 27)), (40, 27));
        let mut frames = vec![background(w, h)];
        // Single pixels on both sides of every block boundary, then the four edges.
        frames.extend((0..w).map(|x| patch((x, x % h, 1, 1), gif::DisposalMethod::Keep, |_, _| 2)));
        for rect in [
            (0, 0, w, 1),
            (0, h - 1, w, 1),
            (0, 0, 1, h),
            (w - 1, 0, 1, h),
            (w - 3, h - 2, 3, 2),
        ] {
            frames.push(patch(rect, gif::DisposalMethod::Keep, |x, y| {
                3 + ((x + y) % 4) as u8
            }));
        }
        assert_matches_reference("edges", (w, h), &frames, (40, 27), usize::MAX);
    }

    #[test]
    fn unscaled_preview_matches_composition() {
        let mut frames = vec![background(30, 20)];
        frames.extend((0..12).map(|i| dot(30, 20, i)));
        frames.push(patch(
            (4, 5, 9, 7),
            gif::DisposalMethod::Background,
            |_, _| 7,
        ));
        frames.push(dot(30, 20, 3));
        assert_matches_reference("same", (30, 20), &frames, (64, 64), usize::MAX);
    }

    #[test]
    fn transparent_pixels_keep_the_canvas() {
        let keep = gif::DisposalMethod::Keep;
        let frames = [
            patch((0, 0, 33, 21), keep, |x, _| (x % 3) as u8),
            patch((0, 0, 33, 21), keep, |_, _| 0),
            patch((2, 3, 25, 15), keep, |x, y| if x == y { 9 } else { 0 }),
            patch(
                (0, 0, 33, 21),
                keep,
                |x, y| {
                    if (x, y) == (32, 20) { 4 } else { 0 }
                },
            ),
        ];
        assert_matches_reference("clear", (33, 21), &frames, (13, 9), usize::MAX);
    }

    #[test]
    fn disposal_reaches_the_next_frame() {
        for (name, dispose) in [
            ("background", gif::DisposalMethod::Background),
            ("previous", gif::DisposalMethod::Previous),
        ] {
            let mut frames = vec![background(50, 40)];
            for i in 0..8 {
                frames.push(patch((i * 5, i * 4, 9, 7), dispose, |x, y| {
                    ((x + y) % 3) as u8 * 5
                }));
                // Only touches a far corner, so the disposed area has to be remembered.
                frames.push(patch((49, i, 1, 1), gif::DisposalMethod::Keep, |_, _| 11));
            }
            // With a small budget, the disposal also falls between reduced frames.
            for capacity in [usize::MAX, 3] {
                assert_matches_reference(name, (50, 40), &frames, (17, 14), capacity);
            }
        }
    }

    #[test]
    fn coalesced_frames_accumulate_skipped_changes() {
        let mut frames = vec![background(80, 45)];
        frames.extend((0..60).map(|i| dot(80, 45, i)));
        for capacity in [1, 4, 7] {
            assert_matches_reference("stride", (80, 45), &frames, (31, 18), capacity);
        }
    }

    #[test]
    fn mixed_partial_frames_match_full_reduction() {
        let mut state = 0x2545_f491_u32;
        let mut random = move |below: u16| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) as u16 % below
        };
        let sizes = [(101, 67, (40, 27)), (97, 13, (96, 96)), (9, 70, (8, 8))];
        for (w, h, max) in sizes {
            let mut frames = vec![background(w, h)];
            for _ in 0..80 {
                let (left, top) = (random(w), random(h));
                let width = 1 + random((w - left).min(12));
                let height = 1 + random((h - top).min(12));
                let dispose = [
                    gif::DisposalMethod::Keep,
                    gif::DisposalMethod::Background,
                    gif::DisposalMethod::Previous,
                ][usize::from(random(3))];
                frames.push(patch((left, top, width, height), dispose, |_, _| {
                    random(16) as u8
                }));
            }
            for capacity in [usize::MAX, 5] {
                assert_matches_reference("mixed", (w, h), &frames, max, capacity);
            }
        }
    }

    #[test]
    fn decodes_frames_duration_and_first_frame() {
        let dir = tmp("dec");
        let path = write_gif(&dir, 64, 32, &[([255, 0, 0], 50), ([0, 0, 255], 30)]);
        let mut got_first = None;
        let p = decode(
            &path,
            (32, 32),
            BUDGET,
            &AtomicBool::new(false),
            |w, h, px| got_first = Some((w, h, px[0..3].to_vec())),
        )
        .unwrap();
        assert_eq!((p.info.width, p.info.height, p.info.frames), (64, 32, 2));
        assert_eq!(p.info.total_cs, 80);
        assert_eq!((p.width, p.height), (32, 16));
        assert_eq!(got_first, Some((32, 16, vec![255, 0, 0])));
        assert!(p.frames[1].0[2] > 200, "second frame is blue");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn exceeded_budget_coalesces_frames_without_losing_duration() {
        let dir = tmp("budget");
        let colors: Vec<_> = (0..20u8).map(|i| ([i * 10, 0, 0], 10)).collect();
        let path = write_gif(&dir, 20, 20, &colors);
        // Four 20×20 frames fit.
        let p = decode(
            &path,
            (20, 20),
            4 * 20 * 20 * 4,
            &AtomicBool::new(false),
            |_, _, _| {},
        )
        .unwrap();
        assert!(p.frames.len() <= 5, "{}", p.frames.len());
        let total: u32 = p.frames.iter().map(|f| f.1).sum();
        assert_eq!(total, 200, "total duration preserved");
        assert_eq!(p.info.frames, 20);
        // Seek a frame that did not fit the playback cache.
        let control = Playback::default();
        control.seek(Some(193));
        let exact = p.seek_frame(&path, 193, &control).unwrap();
        assert_eq!(&exact[..4], &[190, 0, 0, 255]);
        control.seek(Some(5));
        assert!(p.seek_frame(&path, 193, &control).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn gif_from_own_encoder_becomes_a_preview() {
        let dir = tmp("enc");
        let tmp_path = dir.join("x.gif");
        let w = EncoderWorker::spawn(File::create(&tmp_path).unwrap(), 40, 20, 4, 10);
        for (i, rgb) in [[255, 255, 0], [0, 255, 255]].iter().enumerate() {
            w.tx.send(Timed {
                frame: RgbaFrame {
                    width: 40,
                    height: 20,
                    data: solid(40, 20, *rgb),
                },
                delay_cs: 25 + i as u16,
                start_cs: 25 * i as u64,
            })
            .unwrap();
        }
        w.finish().unwrap();
        let p = decode(
            &tmp_path,
            MAX_PX,
            BUDGET,
            &AtomicBool::new(false),
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!((p.info.width, p.info.height, p.info.total_cs), (40, 20, 51));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn size_and_duration_text() {
        assert_eq!(human_bytes(1_258_291), "1.26 MB");
        assert_eq!(human_bytes(5000), "5 KB");
        assert_eq!(human_duration(578), "5.8 s");
        assert_eq!(human_duration(6400), "1 min 04 s");
    }
}
