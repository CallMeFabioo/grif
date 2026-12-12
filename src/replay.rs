//! Instant replay. Only finish opens a file. The worker keeps independent GIF frames
//! so that discarding an earlier frame cannot change the pixels of a later one.

use std::collections::VecDeque;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::encoder::{EncodeStats, RgbaFrame, queue_capacity};
use crate::output::{Stamp, TempGif};
use crate::pipeline::{Finished, PipelineConfig};
use crate::timeline::MIN_DELAY_CS;

/// Separate from the RGBA queue, one pending crop and the worker's current crop.
const HISTORY_BYTES: usize = 64 << 20;

struct Sample {
    frame: RgbaFrame,
    at: Duration,
}

struct Segment {
    sample: Sample,
    end: Duration,
}

struct Worker {
    tx: SyncSender<Segment>,
    cancelled: Arc<AtomicBool>,
    handle: JoinHandle<History>,
}

pub struct Replay {
    dir: PathBuf,
    unique: u64,
    cfg: PipelineConfig,
    window: Duration,
    worker: Option<Worker>,
    pending: Option<Sample>,
    sent_until: Duration,
    coalesced: u64,
}

impl Replay {
    /// Arms an in-memory recording. The caller supplies cropped, opaque, masked frames.
    pub fn new(dir: &Path, unique: u64, cfg: PipelineConfig, seconds: u32) -> Result<Self, String> {
        let start = Instant::now();
        Self::with_clock(dir, unique, cfg, seconds, move || start.elapsed())
    }

    /// Prune static history on active time too. A long pause must leave exactly
    /// the same replay available as saving at the moment it started.
    pub(crate) fn with_clock(
        dir: &Path,
        unique: u64,
        cfg: PipelineConfig,
        seconds: u32,
        now: impl Fn() -> Duration + Send + 'static,
    ) -> Result<Self, String> {
        if !matches!(seconds, 10 | 20 | 30) {
            return Err("choose a replay duration of 10, 20 or 30 seconds".into());
        }
        let window = Duration::from_secs(seconds.into());
        if !(1..=u16::MAX.into()).contains(&cfg.width)
            || !(1..=u16::MAX.into()).contains(&cfg.height)
        {
            return Err("invalid replay dimensions".into());
        }
        let bytes = u64::from(cfg.width) * u64::from(cfg.height) * 4;
        let budget = cfg.queue_budget.min(64 << 20);
        if bytes > budget as u64 || cfg.queue_max_frames == 0 {
            return Err("the selection exceeds the replay queue budget".into());
        }
        let capacity = queue_capacity(bytes as usize, budget, cfg.queue_max_frames.min(8));
        let (tx, rx) = mpsc::sync_channel(capacity);
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let handle = thread::Builder::new()
            .name("grif-replay".into())
            .spawn(move || History::collect(rx, &cancel, window, cfg.quantizer_speed, now))
            .map_err(|e| format!("could not start replay: {e}"))?;
        Ok(Self {
            dir: dir.to_owned(),
            unique,
            cfg,
            window,
            worker: Some(Worker {
                tx,
                cancelled,
                handle,
            }),
            pending: None,
            sent_until: Duration::ZERO,
            coalesced: 0,
        })
    }

    /// Never waits for compression. When the queue fills the latest crop takes
    /// over the dropped interval, keeping its original timestamp for clipping.
    pub fn push(&mut self, mut frame: RgbaFrame, t: Duration) -> Result<(), String> {
        if (frame.width, frame.height) != (self.cfg.width, self.cfg.height)
            || frame.bytes() != frame.width as usize * frame.height as usize * 4
        {
            return Err("invalid replay frame size".into());
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|p| t < p.at || p.frame == frame)
        {
            self.coalesced += 1;
            return Ok(());
        }
        // A caller may reuse a vector with capacity larger than the crop.
        frame.data.shrink_to_fit();
        let Some(sample) = self.pending.replace(Sample { frame, at: t }) else {
            return Ok(());
        };
        let interval = Duration::from_millis(1000 / u64::from(self.cfg.fps.clamp(1, 50)));
        if t == sample.at || t.saturating_sub(self.sent_until) < interval {
            self.coalesced += 1;
            return Ok(());
        }
        let segment = Segment { sample, end: t };
        match self
            .worker
            .as_ref()
            .ok_or("replay closed")?
            .tx
            .try_send(segment)
        {
            Ok(()) => self.sent_until = t,
            Err(TrySendError::Full(_)) => self.coalesced += 1,
            Err(TrySendError::Disconnected(_)) => return Err("replay encoder stopped".into()),
        }
        Ok(())
    }

    /// Call off the UI thread after capture has stopped. No further input is needed.
    pub fn finish(mut self, stop: Duration, stamp: Stamp) -> Result<Finished, String> {
        let worker = self.worker.take().ok_or("replay closed")?;
        drop(worker.tx);
        let mut history = worker
            .handle
            .join()
            .map_err(|_| "replay encoder panicked")?;
        // A callback can arrive during capture shutdown, after the trigger timestamp.
        let cutoff = stop.saturating_sub(self.window);
        history.trim(cutoff);
        while history.frames.back().is_some_and(|f| f.at >= stop) {
            history.remove(history.frames.len() - 1);
        }
        if let Some(sample) = self.pending.take()
            && (sample.at < stop || (sample.at.is_zero() && stop.is_zero()))
        {
            history.add(Segment { sample, end: stop }, self.cfg.quantizer_speed);
        }
        if history.frames.is_empty() {
            return Err("no frames were captured".into());
        }
        let (temp, file) = TempGif::create(&self.dir, self.unique)
            .map_err(|e| format!("could not create file in {}: {e}", self.dir.display()))?;
        let mut enc = gif::Encoder::new(
            BufWriter::new(file),
            self.cfg.width as u16,
            self.cfg.height as u16,
            &[],
        )
        .map_err(gif_error)?;
        enc.set_repeat(gif::Repeat::Infinite).map_err(gif_error)?;
        let mut stats = EncodeStats::default();
        let total = centiseconds(stop - cutoff).max(MIN_DELAY_CS);
        let count = history.frames.len();
        for (i, mut entry) in history.frames.into_iter().enumerate() {
            // Round absolute boundaries only after clipping. Reserve a playable
            // delay for the last frame without extending the requested duration.
            let end = if i + 1 == count {
                total
            } else {
                centiseconds(entry.end.min(stop) - cutoff).min(total - MIN_DELAY_CS)
            };
            let delay = end - stats.total_cs;
            if delay < MIN_DELAY_CS {
                self.coalesced += 1;
                continue;
            }
            entry.frame.delay = delay as u16;
            enc.write_lzw_pre_encoded_frame(&entry.frame)
                .map_err(gif_error)?;
            stats.frames += 1;
            stats.total_cs = end;
        }
        let out = enc.into_inner().map_err(gif_error)?;
        let file = out
            .into_inner()
            .map_err(|e| format!("error saving GIF: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("error saving GIF: {e}"))?;
        drop(file);
        let path = temp
            .publish(stamp)
            .map_err(|e| format!("could not save the GIF: {e}"))?;
        Ok(Finished {
            path,
            stats,
            coalesced: self.coalesced + history.dropped,
        })
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.cancelled.store(true, Ordering::Relaxed);
            drop(worker.tx);
            let _ = worker.handle.join();
        }
    }
}

fn centiseconds(t: Duration) -> u64 {
    ((t.as_micros() + 5_000) / 10_000) as u64
}

fn gif_error(e: gif::EncodingError) -> String {
    format!("error writing GIF: {e}")
}

struct Entry {
    frame: gif::Frame<'static>,
    at: Duration,
    end: Duration,

    bytes: usize,
}

struct History {
    frames: VecDeque<Entry>,
    cutoff: Duration,
    bytes: usize,
    budget: usize,
    dropped: u64,
}

impl History {
    fn new(budget: usize) -> Self {
        Self {
            frames: VecDeque::new(),
            cutoff: Duration::ZERO,
            bytes: 0,
            budget,
            dropped: 0,
        }
    }

    fn collect(
        rx: Receiver<Segment>,
        cancel: &AtomicBool,
        window: Duration,
        speed: i32,
        now: impl Fn() -> Duration,
    ) -> Self {
        let mut history = Self::new(HISTORY_BYTES);
        loop {
            // Even if the desktop goes completely still, release expired pixels.
            let wait = history.frames.front().map_or(window, |f| {
                (f.end + window)
                    .saturating_sub(now())
                    .max(Duration::from_millis(250))
            });
            match rx.recv_timeout(wait) {
                Ok(_) if cancel.load(Ordering::Relaxed) => break,
                Ok(segment) => {
                    history.trim(segment.end.saturating_sub(window));
                    history.add(segment, speed);
                }
                Err(RecvTimeoutError::Timeout) => history.trim(now().saturating_sub(window)),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        history
    }

    fn remove(&mut self, index: usize) {
        self.bytes -= self.frames.remove(index).unwrap().bytes;
    }

    fn trim(&mut self, cutoff: Duration) {
        // Keep only the frame actually spanning the boundary and those after it.
        // A later dropped change must never extend an old frame past its true end.
        self.cutoff = cutoff;
        while self.frames.front().is_some_and(|f| f.end <= cutoff) {
            self.remove(0);
        }
    }

    fn add(&mut self, segment: Segment, speed: i32) {
        let Sample { mut frame, at } = segment.sample;
        let mut frame = gif::Frame::from_rgba_speed(
            frame.width as u16,
            frame.height as u16,
            &mut frame.data,
            speed.clamp(1, 30),
        );
        frame.dispose = gif::DisposalMethod::Keep;
        frame.make_lzw_pre_encoded();
        // gif reserves half the uncompressed length even for a flat color.
        frame.buffer.to_mut().shrink_to_fit();
        let bytes = size_of::<Entry>()
            + frame.buffer.to_mut().capacity()
            + frame.palette.as_ref().map_or(0, Vec::capacity);
        self.frames.push_back(Entry {
            frame,
            at,
            end: segment.end,

            bytes,
        });
        self.bytes += bytes;
        // Merge short spans into their successors, preserving motion throughout
        // the window instead of keeping only a burst at the very end.
        while self.bytes > self.budget {
            let shortest = (0..self.frames.len() - 1)
                .min_by_key(|&i| {
                    let start = if i == 0 {
                        self.cutoff
                    } else {
                        self.frames[i - 1].end
                    };
                    self.frames[i].end.saturating_sub(start)
                })
                .unwrap_or(0);
            self.remove(shortest);
            self.dropped += 1;
        }
    }
}

#[cfg(test)]
mod tests;
