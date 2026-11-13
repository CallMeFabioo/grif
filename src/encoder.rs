//! GIF encoding in a dedicated worker, fed by a bounded queue.
//!
//! The queue capacity is computed from the byte budget: there are never more
//! than `budget` bytes of RGBA frames waiting to be encoded.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

use crate::timeline::Timed;

/// Owned RGBA pixels (already cropped), without stride.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbaFrame {
    pub fn bytes(&self) -> usize {
        self.data.len()
    }
}

/// Queue capacity in frames: fits the budget, between 1 and `max_frames`.
pub fn queue_capacity(frame_bytes: usize, budget: usize, max_frames: usize) -> usize {
    (budget / frame_bytes.max(1)).clamp(1, max_frames.max(1))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EncodeStats {
    pub frames: u64,
    pub total_cs: u64,
}

pub struct EncoderWorker {
    pub tx: SyncSender<Timed<RgbaFrame>>,
    handle: JoinHandle<Result<EncodeStats, String>>,
}

impl EncoderWorker {
    /// Starts the worker writing to `file`. `speed` ranges from 1 (best) to 30 (fastest).
    pub fn spawn(file: File, width: u32, height: u32, capacity: usize, speed: i32) -> Self {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let handle = thread::Builder::new()
            .name("grif-encoder".into())
            .spawn(move || encode(rx, file, width, height, speed))
            .expect("create encoder thread");
        Self { tx, handle }
    }

    /// Closes the queue and waits for the file to be complete (trailer written and data on disk).
    pub fn finish(self) -> Result<EncodeStats, String> {
        drop(self.tx);
        self.handle
            .join()
            .map_err(|_| "the GIF encoder panicked".to_string())?
    }
}

fn encode(
    rx: Receiver<Timed<RgbaFrame>>,
    file: File,
    width: u32,
    height: u32,
    speed: i32,
) -> Result<EncodeStats, String> {
    let (w, h) = (
        u16::try_from(width).map_err(|_| "width exceeds the GIF limit")?,
        u16::try_from(height).map_err(|_| "height exceeds the GIF limit")?,
    );
    let err = |e: gif::EncodingError| format!("error writing GIF: {e}");
    let mut enc = gif::Encoder::new(BufWriter::new(file), w, h, &[]).map_err(err)?;
    enc.set_repeat(gif::Repeat::Infinite).map_err(err)?;
    let mut stats = EncodeStats::default();
    for Timed {
        mut frame,
        delay_cs,
        ..
    } in rx
    {
        if frame.width != width || frame.height != height {
            return Err(format!(
                "frame {}×{} differs from GIF {width}×{height}",
                frame.width, frame.height
            ));
        }
        let mut f = gif::Frame::from_rgba_speed(w, h, &mut frame.data, speed.clamp(1, 30));
        f.delay = delay_cs;
        f.dispose = gif::DisposalMethod::Keep;
        enc.write_frame(&f).map_err(err)?;
        stats.frames += 1;
        stats.total_cs += u64::from(delay_cs);
    }
    if stats.frames == 0 {
        return Err("no frames were captured".into());
    }
    let mut out = enc.into_inner().map_err(err)?;
    out.flush().map_err(|e| format!("error saving GIF: {e}"))?;
    let file = out
        .into_inner()
        .map_err(|e| format!("error saving GIF: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("error saving GIF: {e}"))?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgb: [u8; 3]) -> RgbaFrame {
        let data = (0..w * h)
            .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
            .collect();
        RgbaFrame {
            width: w,
            height: h,
            data,
        }
    }

    pub(crate) fn decode(path: &std::path::Path) -> Vec<(u16, Vec<u8>, (u16, u16))> {
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut d = opts.read_info(File::open(path).unwrap()).unwrap();
        let mut out = Vec::new();
        while let Some(f) = d.read_next_frame().unwrap() {
            out.push((f.delay, f.buffer.to_vec(), (f.width, f.height)));
        }
        out
    }

    #[test]
    fn capacity_respects_byte_budget() {
        let frame = 1920 * 1200 * 4;
        assert_eq!(queue_capacity(frame, 64 << 20, 8), 7);
        assert_eq!(queue_capacity(100, 64 << 20, 8), 8);
        assert_eq!(queue_capacity(usize::MAX, 64 << 20, 8), 1);
    }

    #[test]
    fn generated_gif_has_correct_colors_duration_and_dimensions() {
        let path = std::env::temp_dir().join(format!("grif-enc-{}.gif", std::process::id()));
        let file = File::create(&path).unwrap();
        let w = EncoderWorker::spawn(file, 40, 30, 2, 10);
        let colors = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
        for (i, c) in colors.iter().enumerate() {
            w.tx.send(Timed {
                frame: solid(40, 30, *c),
                delay_cs: 50 + i as u16,
                start_cs: 0,
            })
            .unwrap();
        }
        let stats = w.finish().unwrap();
        assert_eq!(
            stats,
            EncodeStats {
                frames: 3,
                total_cs: 153
            }
        );
        let frames = decode(&path);
        assert_eq!(frames.len(), 3);
        for (i, (delay, px, size)) in frames.iter().enumerate() {
            assert_eq!(*size, (40, 30));
            assert_eq!(*delay, 50 + i as u16);
            let c = colors[i];
            let diff = (0..3)
                .map(|k| (i32::from(px[k]) - i32::from(c[k])).abs())
                .max();
            assert!(diff.unwrap() <= 8, "frame {i}: {:?} vs {c:?}", &px[..4]);
        }
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn recording_without_frames_is_an_error() {
        let path = std::env::temp_dir().join(format!("grif-enc0-{}.gif", std::process::id()));
        let w = EncoderWorker::spawn(File::create(&path).unwrap(), 10, 10, 1, 10);
        assert!(w.finish().is_err());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn incorrectly_sized_frame_is_rejected() {
        let path = std::env::temp_dir().join(format!("grif-enc1-{}.gif", std::process::id()));
        let w = EncoderWorker::spawn(File::create(&path).unwrap(), 10, 10, 1, 10);
        let _ = w.tx.send(Timed {
            frame: solid(5, 5, [0, 0, 0]),
            delay_cs: 10,
            start_cs: 0,
        });
        assert!(w.finish().is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
