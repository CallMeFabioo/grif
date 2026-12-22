//! GIF encoding in a dedicated worker, fed by a bounded queue.
//!
//! The queue capacity is computed from the byte budget: there are never more
//! than `budget` bytes of RGBA frames waiting to be encoded.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use crate::timeline::Timed;

mod delta;
mod palette;

/// Owned opaque RGBA pixels (already cropped), without stride.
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
    pub(crate) written: Arc<AtomicU64>,
    pub tx: SyncSender<Timed<RgbaFrame>>,
    handle: JoinHandle<Result<EncodeStats, String>>,
    gate: Option<Arc<Gate>>,
}

impl EncoderWorker {
    /// Starts the worker writing to `file`. `speed` ranges from 1 (best) to 30 (fastest).
    pub fn spawn(file: File, width: u32, height: u32, capacity: usize, speed: i32) -> Self {
        Self::spawn_gated(file, width, height, capacity, speed, None)
    }

    /// Like [`EncoderWorker::spawn`]; with a gate, the worker takes frames only when the gate
    /// lets it (see [`Gate`]).
    pub fn spawn_gated(
        file: File,
        width: u32,
        height: u32,
        capacity: usize,
        speed: i32,
        gate: Option<Arc<Gate>>,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let worker_gate = gate.clone();
        let written = Arc::new(AtomicU64::new(0));
        let progress = written.clone();
        let handle = thread::Builder::new()
            .name("grif-encoder".into())
            .spawn(move || {
                let _exit = worker_gate.as_deref().map(GateExit);
                encode(
                    rx,
                    file,
                    width,
                    height,
                    speed,
                    worker_gate.as_deref(),
                    &progress,
                )
            })
            .expect("create encoder thread");
        Self {
            tx,
            handle,
            gate,
            written,
        }
    }

    /// Lets the worker drain the queue freely from now on (no-op without a gate).
    pub fn open_gate(&self) {
        if let Some(g) = &self.gate {
            g.open();
        }
    }

    /// Closes the queue and waits for the file to be complete (trailer written and data on disk).
    pub fn finish(self) -> Result<EncodeStats, String> {
        self.open_gate();
        drop(self.tx);
        self.handle
            .join()
            .map_err(|_| "the GIF encoder panicked".to_string())?
    }
}

/// Test hook that makes the encoder's progress an explicit input. With a gate, the worker takes
/// a frame from the queue only inside [`Gate::step`], so a full queue is something a test
/// chooses instead of a race with the encoder thread. Production pipelines have no gate.
#[derive(Debug, Default)]
pub struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct GateState {
    /// The worker may take one frame.
    go: bool,
    /// Ungated: the worker drains the queue on its own.
    open: bool,
    /// What the worker did with the last `go`.
    report: Option<Step>,
    /// The worker has ended (queue closed or an error).
    stopped: bool,
}

/// What one [`Gate::step`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A frame was taken from the queue and encoded.
    Encoded,
    /// The queue was empty.
    Empty,
    /// The worker has ended, usually because writing the file failed.
    Stopped,
}

impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets the worker take one frame and waits until it has encoded it, found the queue empty,
    /// or ended.
    pub fn step(&self) -> Step {
        let mut s = self.lock();
        if s.stopped || s.open {
            return Step::Stopped;
        }
        s.go = true;
        s.report = None;
        self.changed.notify_all();
        loop {
            if let Some(report) = s.report.take() {
                return report;
            }
            s = self.changed.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Stops gating: the worker drains the queue on its own (finish and cancel need it).
    pub fn open(&self) {
        self.lock().open = true;
        self.changed.notify_all();
    }

    /// True once the worker has ended.
    pub fn stopped(&self) -> bool {
        self.lock().stopped
    }

    /// Worker side: the next frame, taken only when the gate allows it.
    fn next(&self, rx: &Receiver<Timed<RgbaFrame>>) -> Option<Timed<RgbaFrame>> {
        loop {
            let mut s = self.lock();
            while !s.go && !s.open {
                s = self.changed.wait(s).unwrap_or_else(PoisonError::into_inner);
            }
            if s.open {
                drop(s);
                return rx.recv().ok();
            }
            s.go = false;
            drop(s);
            match rx.try_recv() {
                Ok(frame) => return Some(frame),
                Err(TryRecvError::Empty) => self.report(Step::Empty),
                Err(TryRecvError::Disconnected) => return None,
            }
        }
    }

    fn report(&self, step: Step) {
        self.lock().report = Some(step);
        self.changed.notify_all();
    }
}

/// Marks the gate stopped when the worker ends, however it ends.
struct GateExit<'a>(&'a Gate);

impl Drop for GateExit<'_> {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        s.stopped = true;
        s.report = Some(Step::Stopped);
        self.0.changed.notify_all();
    }
}

/// Include bytes that have reached the buffer but not yet the filesystem.
struct Metered {
    output: BufWriter<File>,
    bytes: u64,
}

impl Write for Metered {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.output.write(buf)?;
        self.bytes += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.output.flush()
    }
}

fn encode(
    rx: Receiver<Timed<RgbaFrame>>,
    file: File,
    width: u32,
    height: u32,
    speed: i32,
    gate: Option<&Gate>,
    written: &AtomicU64,
) -> Result<EncodeStats, String> {
    let (w, h) = (
        u16::try_from(width).map_err(|_| "width exceeds the GIF limit")?,
        u16::try_from(height).map_err(|_| "height exceeds the GIF limit")?,
    );
    if w == 0 || h == 0 {
        return Err("empty GIF dimensions".into());
    }
    let frame_bytes = usize::from(w) * usize::from(h) * 4;
    let err = |e: gif::EncodingError| format!("error writing GIF: {e}");
    let mut enc = gif::Encoder::new(
        Metered {
            output: BufWriter::new(file),
            bytes: 0,
        },
        w,
        h,
        &[],
    )
    .map_err(err)?;
    enc.set_repeat(gif::Repeat::Infinite).map_err(err)?;
    let mut stats = EncodeStats::default();
    let mut previous = None;
    let next = || match gate {
        None => rx.recv().ok(),
        Some(g) => g.next(&rx),
    };
    while let Some(Timed {
        mut frame,
        delay_cs,
        ..
    }) = next()
    {
        if frame.width != width || frame.height != height {
            return Err(format!(
                "frame {}×{} differs from GIF {width}×{height}",
                frame.width, frame.height
            ));
        }
        if frame.data.len() != frame_bytes {
            return Err("incorrect RGBA frame length".into());
        }
        let mut f = delta::encode(w, h, &mut frame.data, previous.take(), speed.clamp(1, 30));
        f.delay = delay_cs;
        f.dispose = gif::DisposalMethod::Keep;
        enc.write_frame(&f).map_err(err)?;
        written.store(enc.get_ref().bytes, Ordering::Relaxed);
        previous = Some(frame.data);
        stats.frames += 1;
        stats.total_cs += u64::from(delay_cs);
        if let Some(g) = gate {
            g.report(Step::Encoded);
        }
    }
    if stats.frames == 0 {
        return Err("no frames were captured".into());
    }
    let mut out = enc.into_inner().map_err(err)?.output;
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
    fn cursor_motion_erasure_and_loop_restart_compose_with_exact_timing() {
        let (temp, file) = crate::output::TempGif::create(&std::env::temp_dir(), 1).unwrap();
        let worker = EncoderWorker::spawn(file, 12, 8, 1, 10);
        let mut background = solid(12, 8, [30, 45, 60]);
        for (i, px) in background
            .data
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            px[0] = i as u8;
        }
        let cursor = |x: usize, y: usize| {
            let mut frame = background.clone();
            for i in [y * 12 + x, (y + 1) * 12 + x, (y + 1) * 12 + x + 1] {
                frame.data[i * 4..i * 4 + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
            frame
        };
        let steps = [
            (cursor(2, 1), 7, (0, 0, 12, 8)),
            (cursor(10, 6), 2, (2, 1, 10, 7)),
            (background.clone(), 39, (10, 6, 2, 2)),
            (background.clone(), 60000, (0, 0, 1, 1)),
            (cursor(0, 0), 11, (0, 0, 2, 2)),
        ];
        let mut start_cs = 0;
        for (frame, delay_cs, _) in &steps {
            worker
                .tx
                .send(Timed {
                    frame: frame.clone(),
                    start_cs,
                    delay_cs: *delay_cs,
                })
                .unwrap();
            start_cs += u64::from(*delay_cs);
        }
        let stats = worker.finish().unwrap();
        assert_eq!(stats.frames, 5);
        assert_eq!(stats.total_cs, 60059);

        // Restart playback over the final canvas, without clearing it.
        let mut canvas = vec![[0; 4]; 12 * 8];
        for _ in 0..2 {
            let mut opts = gif::DecodeOptions::new();
            opts.set_color_output(gif::ColorOutput::RGBA);
            let mut dec = opts.read_info(File::open(temp.path()).unwrap()).unwrap();
            assert_eq!(dec.repeat(), gif::Repeat::Infinite);
            for (expected, delay, rect) in &steps {
                let f = dec.read_next_frame().unwrap().unwrap();
                assert_eq!(f.delay, *delay);
                assert_eq!(f.dispose, gif::DisposalMethod::Keep);
                assert_eq!((f.left, f.top, f.width, f.height), *rect);
                for (y, row) in f
                    .buffer
                    .as_chunks::<4>()
                    .0
                    .chunks(f.width as usize)
                    .enumerate()
                {
                    for (x, &px) in row.iter().enumerate() {
                        let i = (y + f.top as usize) * 12 + x + f.left as usize;
                        if px[3] != 0 {
                            canvas[i] = px;
                        }
                    }
                }
                assert_eq!(canvas.as_flattened(), expected.data);
            }
            assert!(dec.read_next_frame().unwrap().is_none());
        }
    }

    #[test]
    fn sparse_changes_do_not_requantize_the_gradient_between_them() {
        let (temp, file) = crate::output::TempGif::create(&std::env::temp_dir(), 2).unwrap();
        let worker = EncoderWorker::spawn(file, 64, 32, 1, 10);
        let mut frame = solid(64, 32, [0, 0, 120]);
        for (i, px) in frame.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px[0] = (i % 64 * 4) as u8;
            px[1] = (i / 64 * 8) as u8;
        }
        worker
            .tx
            .send(Timed {
                frame: frame.clone(),
                start_cs: 0,
                delay_cs: 5,
            })
            .unwrap();
        let pixels = frame.data.as_chunks_mut::<4>().0;
        pixels[0] = [255; 4];
        pixels[64 * 32 - 1] = [0, 0, 0, 255];
        worker
            .tx
            .send(Timed {
                frame,
                start_cs: 5,
                delay_cs: 5,
            })
            .unwrap();
        worker.finish().unwrap();
        let frames = decode(temp.path());
        let patch = frames[1].1.as_chunks::<4>().0;
        assert_eq!(frames[1].2, (64, 32));
        assert_eq!(patch[0], [255; 4]);
        assert_eq!(patch[patch.len() - 1], [0, 0, 0, 255]);
        assert!(patch[1..patch.len() - 1].iter().all(|px| px[3] == 0));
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
