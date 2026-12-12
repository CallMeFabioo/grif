//! Recording pipeline: timeline -> bounded queue -> encoder -> temp file -> publish.
//!
//! Independent of the frame source: Windows capture feeds `push`, tests use synthetic frames.
//! `push` never blocks: when the queue is full the frame is coalesced (reduces FPS, preserves duration).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::TrySendError;
use std::time::Duration;

use crate::encoder::{EncodeStats, EncoderWorker, Gate, RgbaFrame, queue_capacity};
use crate::output::{Stamp, TempGif};
use crate::timeline::Timeline;

#[derive(Clone, Copy, Debug)]
pub struct PipelineConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Byte budget of the queue between capture and encoder.
    pub queue_budget: usize,
    pub queue_max_frames: usize,
    /// NeuQuant quantizer speed (1 best ... 30 fastest).
    pub quantizer_speed: i32,
}

impl PipelineConfig {
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        Self {
            width,
            height,
            fps,
            queue_budget: 64 << 20,
            queue_max_frames: 8,
            quantizer_speed: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub path: PathBuf,
    pub stats: EncodeStats,
    pub coalesced: u64,
}

pub struct Pipeline {
    timeline: Timeline<RgbaFrame>,
    // Option to allow finalizing/cancelling from `Drop`.
    encoder: Option<EncoderWorker>,
    temp: Option<TempGif>,
    failed: Option<String>,
    duplicates: u64,
}

impl Pipeline {
    pub fn new(dir: &Path, unique: u64, cfg: PipelineConfig) -> Result<Self, String> {
        Self::with_gate(dir, unique, cfg, None)
    }

    /// Like [`Pipeline::new`]; a gate lets a test decide when the encoder takes each frame.
    pub fn with_gate(
        dir: &Path,
        unique: u64,
        cfg: PipelineConfig,
        gate: Option<Arc<Gate>>,
    ) -> Result<Self, String> {
        let (temp, file) = TempGif::create(dir, unique)
            .map_err(|e| format!("could not create file in {}: {e}", dir.display()))?;
        let frame_bytes = cfg.width as usize * cfg.height as usize * 4;
        let capacity = queue_capacity(frame_bytes, cfg.queue_budget, cfg.queue_max_frames);
        let encoder = EncoderWorker::spawn_gated(
            file,
            cfg.width,
            cfg.height,
            capacity,
            cfg.quantizer_speed,
            gate,
        );
        Ok(Self {
            timeline: Timeline::new(cfg.fps),
            encoder: Some(encoder),
            temp: Some(temp),
            failed: None,
            duplicates: 0,
        })
    }

    /// Receives a frame with time relative to the start. Does not block.
    pub fn push(&mut self, frame: RgbaFrame, t: Duration) -> Result<(), String> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        // Repeated content (another part of the monitor changed): the pending keeps holding.
        if self.timeline.same_as_pending(&frame) {
            self.duplicates += 1;
            return Ok(());
        }
        let Some(done) = self.timeline.push(frame, t) else {
            return Ok(());
        };
        let Some(enc) = &self.encoder else {
            return Err("pipeline closed".into());
        };
        match enc.tx.try_send(done) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(done)) => {
                self.timeline.reclaim(done);
                Ok(())
            }
            Err(TrySendError::Disconnected(_)) => {
                let msg = "the GIF encoder stopped unexpectedly".to_string();
                self.failed = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// Finishes at instant `stop` (relative to the start), waits for the encoder and publishes the GIF.
    pub fn finish(mut self, stop: Duration, stamp: Stamp) -> Result<Finished, String> {
        let encoder = self.encoder.take().ok_or("pipeline closed")?;
        let temp = self.temp.take().ok_or("pipeline closed")?;
        let timeline = std::mem::replace(&mut self.timeline, Timeline::new(1));
        let coalesced = timeline.coalesced + self.duplicates;
        encoder.open_gate();
        if let Some(last) = timeline.finish(stop) {
            // Blocks: we are outside capture and the UI.
            let _ = encoder.tx.send(last);
        }
        let stats = encoder.finish()?;
        if let Some(e) = self.failed.take() {
            return Err(e);
        }
        let path = temp
            .publish(stamp)
            .map_err(|e| format!("could not save the GIF: {e}"))?;
        Ok(Finished {
            path,
            stats,
            coalesced,
        })
    }

    pub fn temp_path(&self) -> Option<&Path> {
        self.temp.as_ref().map(|t| t.path())
    }

    pub(crate) fn written(&self) -> Arc<std::sync::atomic::AtomicU64> {
        self.encoder
            .as_ref()
            .expect("active encoder")
            .written
            .clone()
    }
}

impl Drop for Pipeline {
    /// Cancellation: closes the encoder (releasing the file) before removing the temp file.
    fn drop(&mut self) {
        if let Some(enc) = self.encoder.take() {
            let _ = enc.finish();
        }
        self.temp.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("grif-pipe-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn frame(v: u8) -> RgbaFrame {
        RgbaFrame {
            width: 16,
            height: 8,
            data: (0..16 * 8).flat_map(|_| [v, v, v, 255]).collect(),
        }
    }

    const STAMP: Stamp = Stamp {
        year: 2026,
        month: 1,
        day: 2,
        hour: 3,
        minute: 4,
        second: 5,
    };

    fn decode(path: &Path) -> Vec<(u16, u8)> {
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut d = opts.read_info(fs::File::open(path).unwrap()).unwrap();
        let mut out = Vec::new();
        while let Some(f) = d.read_next_frame().unwrap() {
            out.push((f.delay, f.buffer[0]));
        }
        out
    }

    #[test]
    fn gif_duration_matches_real_duration_including_static_segment() {
        let d = dir("dur");
        let mut p = Pipeline::new(&d, 1, PipelineConfig::new(16, 8, 15)).unwrap();
        p.push(frame(0), Duration::from_millis(10)).unwrap();
        p.push(frame(100), Duration::from_millis(500)).unwrap();
        p.push(frame(200), Duration::from_millis(1000)).unwrap();
        // 2 s of static screen until stop.
        let done = p.finish(Duration::from_millis(3000), STAMP).unwrap();
        assert_eq!(done.stats.total_cs, 300);
        let frames = decode(&done.path);
        assert_eq!(frames.iter().map(|f| u32::from(f.0)).sum::<u32>(), 300);
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[2].0, 200, "last frame covers the static segment");
        assert!(frames[2].1 >= 195, "final content present");
        assert_eq!(
            fs::read_dir(&d).unwrap().count(),
            1,
            "only the published GIF, no temporary files"
        );
    }

    #[test]
    fn repeated_frames_do_not_create_new_frames_but_preserve_time() {
        let d = dir("dup");
        let mut p = Pipeline::new(&d, 1, PipelineConfig::new(16, 8, 15)).unwrap();
        for i in 0..20 {
            p.push(frame(7), Duration::from_millis(i * 100)).unwrap();
        }
        let done = p.finish(Duration::from_millis(2500), STAMP).unwrap();
        assert_eq!(done.stats.frames, 1);
        assert_eq!(done.stats.total_cs, 250);
    }

    #[test]
    fn cancel_removes_temporary_file() {
        let d = dir("cancel");
        let mut p = Pipeline::new(&d, 1, PipelineConfig::new(16, 8, 15)).unwrap();
        p.push(frame(1), Duration::ZERO).unwrap();
        let tmp = p.temp_path().unwrap().to_path_buf();
        assert!(tmp.exists());
        drop(p);
        assert!(!tmp.exists());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
    }

    #[test]
    fn saturated_queue_does_not_block_and_preserves_duration() {
        let d = dir("sat");
        let mut cfg = PipelineConfig::new(16, 8, 50);
        cfg.queue_max_frames = 1;
        let mut p = Pipeline::new(&d, 1, cfg).unwrap();
        // 2000 frames in a row without pause: push never blocks.
        let t0 = std::time::Instant::now();
        for i in 0..2000u64 {
            p.push(frame((i % 250) as u8), Duration::from_millis(i * 20))
                .unwrap();
        }
        assert!(t0.elapsed() < Duration::from_secs(5));
        let done = p.finish(Duration::from_millis(40_000), STAMP).unwrap();
        assert_eq!(done.stats.total_cs, 4000);
        assert!(done.stats.frames <= 2000);
    }
}
