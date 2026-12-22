//! GIF encoding on a few worker threads, fed by a bounded queue.
//!
//! The queue capacity is computed from the byte budget, and frames being encoded count
//! against it.
//!
//! A frame's patch depends only on the source frame before it, so identical workers take
//! frames in turn, encode them in parallel and write them back in order. The file is the
//! same, byte for byte, with any number of workers.

use std::fs::File;
use std::io::{BufWriter, ErrorKind, Write};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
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

/// Threads that encode. Each one takes a slot of the queue's `capacity`, so the queue holds
/// `workers - 1` frames less. On top of that, every worker can keep the previous source frame,
/// a scratch copy of the changed rectangle (with the quantizer's working data) and its
/// compressed patch, which is why there are at most four.
fn worker_count(capacity: usize) -> usize {
    let cores = thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).min(4).min(capacity).max(1)
}

const PANICKED: &str = "the GIF encoder panicked";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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
        // A gate steps one frame at a time.
        let workers = if gate.is_some() {
            1
        } else {
            worker_count(capacity)
        };
        let config = Config {
            width,
            height,
            speed,
            workers,
        };
        Self::start(file, config, capacity, gate)
    }

    fn start(file: File, config: Config, capacity: usize, gate: Option<Arc<Gate>>) -> Self {
        let (tx, rx) = mpsc::sync_channel(capacity.saturating_sub(config.workers - 1));
        let worker_gate = gate.clone();
        let written = Arc::new(AtomicU64::new(0));
        let progress = written.clone();
        let handle = thread::Builder::new()
            .name("grif-encoder".into())
            .spawn(move || {
                let _exit = worker_gate.as_deref().map(GateExit);
                encode(rx, file, config, worker_gate.as_deref(), &progress)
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
        self.handle.join().map_err(|_| PANICKED.to_string())?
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

    fn lock(&self) -> MutexGuard<'_, GateState> {
        lock(&self.state)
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
    /// Discard everything from now on. `gif::Encoder` writes its trailer when dropped and
    /// panics if that fails, which would hide the error that made us drop it.
    broken: bool,
}

impl Write for Metered {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.broken {
            return Ok(buf.len());
        }
        let n = self
            .output
            .write(buf)
            .inspect_err(|e| self.broken = e.kind() != ErrorKind::Interrupted)?;
        self.bytes += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.output.flush()
    }
}

#[derive(Clone, Copy)]
struct Config {
    width: u32,
    height: u32,
    speed: i32,
    workers: usize,
}

/// What the workers share. No thread holds both locks at once.
struct Shared<'a> {
    input: Mutex<Input>,
    output: Mutex<Output>,
    /// Signalled when `output` advances or fails.
    turn: Condvar,
    /// Set under the `output` lock: no more frames will be written.
    failed: AtomicBool,
    width: u16,
    height: u16,
    speed: i32,
    gate: Option<&'a Gate>,
    written: &'a AtomicU64,
}

struct Input {
    /// `None` once no more frames may be taken, so that senders see the disconnection.
    rx: Option<Receiver<Timed<RgbaFrame>>>,
    /// Sequence number of the next frame taken.
    seq: u64,
    previous: Option<Arc<Vec<u8>>>,
}

struct Output {
    gif: gif::Encoder<Metered>,
    /// Sequence number of the next frame to write.
    seq: u64,
    stats: EncodeStats,
    /// The first error in frame order.
    error: Option<String>,
}

/// A validated frame and the one it is compared with.
struct Source {
    current: Arc<Vec<u8>>,
    previous: Option<Arc<Vec<u8>>>,
    delay_cs: u16,
}

fn write_error(e: gif::EncodingError) -> String {
    format!("error writing GIF: {e}")
}

/// Turns a panic into an error, so that it takes its turn like any other frame.
fn caught<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    panic::catch_unwind(AssertUnwindSafe(work)).map_err(|_| PANICKED.to_string())
}

impl Shared<'_> {
    fn work(&self) {
        while let Some((seq, source)) = self.take() {
            let patch = source.and_then(|source| caught(move || self.patch(source)));
            if !self.commit(seq, patch) {
                break;
            }
        }
        if self.failed.load(Ordering::Acquire) {
            // Waits for a worker that is receiving, at most until the next frame arrives.
            lock(&self.input).rx = None;
        }
    }

    /// The next frame and its place in the file. An invalid frame gets a place too, so the
    /// frames before it are written first.
    fn take(&self) -> Option<(u64, Result<Source, String>)> {
        let mut input = lock(&self.input);
        let rx = input.rx.as_ref()?;
        let received = match self.gate {
            None => rx.recv().ok(),
            Some(g) => g.next(rx),
        };
        if self.failed.load(Ordering::Acquire) {
            input.rx = None;
            return None;
        }
        let Timed {
            mut frame,
            delay_cs,
            ..
        } = received?;
        let seq = input.seq;
        input.seq += 1;
        let (width, height) = (u32::from(self.width), u32::from(self.height));
        let invalid = if frame.width != width || frame.height != height {
            Some(format!(
                "frame {}×{} differs from GIF {width}×{height}",
                frame.width, frame.height
            ))
        } else if frame.data.len() != width as usize * height as usize * 4 {
            Some("incorrect RGBA frame length".into())
        } else {
            None
        };
        if let Some(error) = invalid {
            input.rx = None;
            return Some((seq, Err(error)));
        }
        // The desktop is opaque. Only the encoder may introduce transparency.
        for px in frame.data.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        let current = Arc::new(frame.data);
        let previous = input.previous.replace(current.clone());
        Some((
            seq,
            Ok(Source {
                current,
                previous,
                delay_cs,
            }),
        ))
    }

    /// Quantizes and compresses one frame, without holding any lock.
    fn patch(&self, source: Source) -> gif::Frame<'static> {
        let previous = source.previous.as_ref().map(|p| p.as_slice());
        let mut f = delta::encode(
            self.width,
            self.height,
            &source.current,
            previous,
            self.speed,
        );
        f.delay = source.delay_cs;
        f.dispose = gif::DisposalMethod::Keep;
        f.make_lzw_pre_encoded();
        f
    }

    /// Writes frame `seq` after every earlier one. False once the recording has failed.
    fn commit(&self, seq: u64, patch: Result<gif::Frame<'static>, String>) -> bool {
        let mut out = lock(&self.output);
        loop {
            if self.failed.load(Ordering::Acquire) {
                return false;
            }
            if out.seq == seq {
                break;
            }
            out = self.turn.wait(out).unwrap_or_else(PoisonError::into_inner);
        }
        let written = patch.and_then(|f| {
            caught(|| out.gif.write_lzw_pre_encoded_frame(&f))?.map_err(write_error)?;
            Ok(f.delay)
        });
        let ok = written.is_ok();
        match written {
            Ok(delay_cs) => {
                self.written
                    .store(out.gif.get_ref().bytes, Ordering::Relaxed);
                out.seq += 1;
                out.stats.frames += 1;
                out.stats.total_cs += u64::from(delay_cs);
                if let Some(g) = self.gate {
                    g.report(Step::Encoded);
                }
            }
            Err(error) => {
                out.error = Some(error);
                self.failed.store(true, Ordering::Release);
            }
        }
        self.turn.notify_all();
        ok
    }
}

fn encode(
    rx: Receiver<Timed<RgbaFrame>>,
    file: File,
    config: Config,
    gate: Option<&Gate>,
    written: &AtomicU64,
) -> Result<EncodeStats, String> {
    let (w, h) = (
        u16::try_from(config.width).map_err(|_| "width exceeds the GIF limit")?,
        u16::try_from(config.height).map_err(|_| "height exceeds the GIF limit")?,
    );
    if w == 0 || h == 0 {
        return Err("empty GIF dimensions".into());
    }
    let mut enc = gif::Encoder::new(
        Metered {
            output: BufWriter::new(file),
            bytes: 0,
            broken: false,
        },
        w,
        h,
        &[],
    )
    .map_err(write_error)?;
    enc.set_repeat(gif::Repeat::Infinite).map_err(write_error)?;
    let shared = Shared {
        input: Mutex::new(Input {
            rx: Some(rx),
            seq: 0,
            previous: None,
        }),
        output: Mutex::new(Output {
            gif: enc,
            seq: 0,
            stats: EncodeStats::default(),
            error: None,
        }),
        turn: Condvar::new(),
        failed: AtomicBool::new(false),
        width: w,
        height: h,
        speed: config.speed.clamp(1, 30),
        gate,
        written,
    };
    thread::scope(|scope| {
        for _ in 1..config.workers {
            // A helper that can't start only costs speed: this thread encodes too.
            let _ = thread::Builder::new()
                .name("grif-encoder".into())
                .spawn_scoped(scope, || shared.work());
        }
        shared.work();
    });
    let Output {
        mut gif,
        stats,
        error,
        ..
    } = shared
        .output
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    let error = error.or_else(|| (stats.frames == 0).then(|| "no frames were captured".into()));
    if let Some(error) = error {
        gif.get_mut().broken = true;
        return Err(error);
    }
    let mut out = gif.into_inner().map_err(write_error)?.output;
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
    use std::time::{Duration, Instant};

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

    /// Frame `n` of a repeating mix: a full change of many colors, a small cursor move and
    /// an exact repeat, so that workers finish out of order.
    fn mixed(w: u32, h: u32, n: u32, last: &RgbaFrame) -> RgbaFrame {
        let mut frame = last.clone();
        match n % 4 {
            0 => {
                for (i, px) in (0..).zip(frame.data.as_chunks_mut::<4>().0) {
                    let v = (i + n * 977).wrapping_mul(0x9e37_79b9);
                    *px = [(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, 0];
                }
            }
            1 | 2 => {
                let i = ((n * 37 % h) * w + n * 53 % w) as usize * 4;
                frame.data[i..i + 4].copy_from_slice(&[255, n as u8, 0, 255]);
            }
            _ => {}
        }
        frame
    }

    fn start(file: File, size: (u32, u32), workers: usize) -> EncoderWorker {
        let config = Config {
            width: size.0,
            height: size.1,
            speed: 10,
            workers,
        };
        EncoderWorker::start(file, config, 8, None)
    }

    /// `finish()`, failing the test instead of hanging it.
    fn finish_in_time(worker: EncoderWorker) -> Result<EncodeStats, String> {
        let (done, result) = mpsc::channel();
        thread::spawn(move || done.send(worker.finish()));
        result
            .recv_timeout(Duration::from_secs(60))
            .expect("finish() hung")
    }

    #[test]
    fn several_workers_write_the_same_bytes_as_one() {
        let record = |workers: usize, unique: u64| {
            let (temp, file) =
                crate::output::TempGif::create(&std::env::temp_dir(), unique).unwrap();
            let worker = start(file, (96, 64), workers);
            let mut frame = solid(96, 64, [20, 40, 60]);
            for n in 0..80 {
                frame = mixed(96, 64, n, &frame);
                worker
                    .tx
                    .send(Timed {
                        frame: frame.clone(),
                        start_cs: u64::from(n) * 7,
                        delay_cs: 2 + n as u16 % 5,
                    })
                    .unwrap();
            }
            let stats = finish_in_time(worker).unwrap();
            (stats, std::fs::read(temp.path()).unwrap())
        };
        let (stats, bytes) = record(1, 101);
        assert_eq!(stats.frames, 80);
        for (workers, unique) in [(2, 102), (4, 103)] {
            let (s, b) = record(workers, unique);
            assert_eq!(s, stats);
            assert!(b == bytes, "{workers} workers wrote a different file");
        }
    }

    #[test]
    fn invalid_frame_mid_stream_fails_with_several_workers() {
        let (_temp, file) = crate::output::TempGif::create(&std::env::temp_dir(), 104).unwrap();
        let worker = start(file, (96, 64), 4);
        let mut frame = solid(96, 64, [20, 40, 60]);
        for n in 0..40 {
            frame = mixed(96, 64, n, &frame);
            let frame = if n == 20 {
                solid(5, 5, [0, 0, 0])
            } else {
                frame.clone()
            };
            // Fails once the encoder has dropped the queue.
            let _ = worker.tx.send(Timed {
                frame,
                start_cs: 0,
                delay_cs: 5,
            });
        }
        let error = finish_in_time(worker).unwrap_err();
        assert!(error.contains("differs from GIF"), "{error}");
    }

    #[test]
    fn write_failure_disconnects_and_fails_with_several_workers() {
        let (temp, file) = crate::output::TempGif::create(&std::env::temp_dir(), 105).unwrap();
        drop(file);
        let worker = start(File::open(temp.path()).unwrap(), (96, 64), 4);
        let mut frame = solid(96, 64, [20, 40, 60]);
        let deadline = Instant::now() + Duration::from_secs(60);
        for n in 0.. {
            frame = mixed(96, 64, n, &frame);
            let sent = worker.tx.try_send(Timed {
                frame: frame.clone(),
                start_cs: 0,
                delay_cs: 5,
            });
            if let Err(mpsc::TrySendError::Disconnected(_)) = sent {
                break;
            }
            assert!(Instant::now() < deadline, "the queue was never dropped");
            thread::sleep(Duration::from_millis(1));
        }
        let error = finish_in_time(worker).unwrap_err();
        assert!(error.starts_with("error writing GIF"), "{error}");
    }
}
