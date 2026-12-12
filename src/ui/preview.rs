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
    for oy in 0..oh {
        let y0 = oy * h / oh;
        let y1 = ((oy + 1) * h / oh).max(y0 + 1).min(h);
        for ox in 0..ow {
            let x0 = ox * w / ow;
            let x1 = ((ox + 1) * w / ow).max(x0 + 1).min(w);
            let mut acc = [0u32; 4];
            for y in y0..y1 {
                let row = (y * w) as usize * 4;
                for x in x0..x1 {
                    let i = row + x as usize * 4;
                    for c in 0..4 {
                        acc[c] += u32::from(src[i + c]);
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
    out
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
        let saved = (frame.dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
        for y in 0..fh.min(h.saturating_sub(fy)) {
            for x in 0..fw.min(w.saturating_sub(fx)) {
                let s = ((y * fw + x) * 4) as usize;
                if frame.buffer[s + 3] == 0 {
                    continue;
                }
                let d = (((fy + y) * w + fx + x) * 4) as usize;
                canvas[d..d + 4].copy_from_slice(&frame.buffer[s..s + 4]);
            }
        }
        let delay = u32::from(frame.delay).max(1);
        total_cs = total_cs.checked_add(delay).ok_or("GIF is too long")?;
        if (count as usize).is_multiple_of(stride) {
            let small = downscale(&canvas, w, h, ow, oh);
            if count == 0 {
                first(ow, oh, &small);
            }
            frames.push((small, delay));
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
        match frame.dispose {
            gif::DisposalMethod::Background => {
                for y in fy..(fy + fh).min(h) {
                    for x in fx..(fx + fw).min(w) {
                        let d = ((y * w + x) * 4) as usize;
                        canvas[d..d + 4].fill(0);
                    }
                }
            }
            gif::DisposalMethod::Previous => {
                if let Some(saved) = saved {
                    canvas = saved;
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
