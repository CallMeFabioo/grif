//! Windows capture (Windows Graphics Capture via `windows-capture`).
//!
//! - The monitor is identified by its native `HMONITOR`.
//! - Cropping happens in the callback: only the selection's pixels leave it, as an owned `RgbaFrame`.
//! - The API's `Frame` never leaves the capture callback/thread.
//! - Stopping does not depend on a new frame: the stop instant is read from the clock (QPC) and
//!   the last pending frame lasts until then.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

use crate::demo::{Demo, DemoOptions};
use crate::encoder::RgbaFrame;
use crate::geometry::{MonitorGeometry, MonitorRect, validate_masks};
use crate::output::Stamp;
use crate::pipeline::{Finished, Pipeline, PipelineConfig};
use crate::replay::Replay;
use crate::session::Target;

/// System clock in 100 ns units, the same base as the frames' `SystemRelativeTime`.
pub fn qpc_100ns() -> i64 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: valid pointers to local i64s.
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    (i128::from(c) * 10_000_000 / i128::from(f.max(1))) as i64
}

/// Physical geometry of a monitor by its `HMONITOR`. `None` if it no longer exists.
pub fn monitor_geometry(hmonitor: isize) -> Option<MonitorGeometry> {
    let h = HMONITOR(hmonitor as *mut _);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` has the correct cbSize; an invalid HMONITOR simply fails.
    if !unsafe { GetMonitorInfoW(h, &mut info) }.as_bool() {
        return None;
    }
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcMonitor;
    let (mut dx, mut dy) = (96u32, 96u32);
    // SAFETY: outputs are local u32 values.
    let scale = match unsafe { GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) } {
        Ok(()) => f64::from(dx) / 96.0,
        Err(_) => 1.0,
    };
    Some(MonitorGeometry {
        origin: (left, top),
        size: ((right - left) as u32, (bottom - top) as u32),
        scale,
    })
}

/// Monitor containing the point in global physical pixels.
pub fn monitor_at(x: i32, y: i32) -> Option<isize> {
    // SAFETY: call without pointers.
    let h = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
    (!h.is_invalid()).then_some(h.0 as isize)
}

/// Local date/time for the file name.
pub fn local_stamp() -> Stamp {
    // SAFETY: no input pointers.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Stamp {
        year: t.wYear,
        month: t.wMonth as u8,
        day: t.wDay as u8,
        hour: t.wHour as u8,
        minute: t.wMinute as u8,
        second: t.wSecond as u8,
    }
}

/// Asynchronous capture notices to the controller.
pub type Notify = Arc<dyn Fn(String) + Send + Sync>;

/// Timestamps from the capture pool can predate delivery. After a resume, reject
/// anything composed before the current interval, even if delivered while running.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Interval {
    Initial(i64),
    Resumed(i64),
    Paused,
    Stopped,
}

struct Timing {
    interval: Interval,
    accumulated: Duration,
    limit: Duration,
}

impl Timing {
    fn new(start: i64, limit: Duration) -> Self {
        Self {
            interval: Interval::Initial(start),
            accumulated: Duration::ZERO,
            limit,
        }
    }

    fn elapsed(&self, now: i64) -> Duration {
        let ticks = match self.interval {
            Interval::Initial(start) | Interval::Resumed(start) => (now - start).max(0) as u64,
            Interval::Paused | Interval::Stopped => 0,
        };
        (self.accumulated + Duration::from_nanos(ticks * 100)).min(self.limit)
    }

    fn frame_time(&self, timestamp: Option<i64>) -> Option<Duration> {
        let ts = match self.interval {
            Interval::Initial(_) => timestamp.unwrap_or_else(qpc_100ns),
            Interval::Resumed(start) => timestamp.filter(|ts| *ts >= start)?,
            Interval::Paused | Interval::Stopped => return None,
        };
        let elapsed = self.elapsed(ts);
        // Leave room for the GIF's minimum final delay even when Stop is delivered late.
        let tail = Duration::from_millis(crate::timeline::MIN_DELAY_CS * 10);
        (elapsed + tail <= self.limit).then_some(elapsed)
    }

    fn set_paused(&mut self, paused: bool, now: i64) {
        match (self.interval, paused) {
            (Interval::Initial(_) | Interval::Resumed(_), true) => {
                self.accumulated = self.elapsed(now);
                self.interval = Interval::Paused;
            }
            (Interval::Paused, false) => self.interval = Interval::Resumed(now),
            _ => {}
        }
    }
}

/// Only short clock operations share this lock. Never hold it across a GPU
/// readback, a pipeline operation or an update to the UI.
pub(crate) struct Clock {
    written: Arc<AtomicU64>,
    timing: Arc<Mutex<Timing>>,
    changed: Condvar,
}

impl Clock {
    pub fn encoded_bytes(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }

    pub fn progress(&self) -> (Duration, bool) {
        let timing = self.timing.lock().unwrap();
        (
            timing.elapsed(qpc_100ns()),
            matches!(timing.interval, Interval::Paused),
        )
    }

    pub fn set_paused(&self, paused: bool) {
        self.timing.lock().unwrap().set_paused(paused, qpc_100ns());
        self.changed.notify_all();
    }

    /// Freeze at the command, before the worker joins Windows capture.
    pub fn stop(&self) -> Duration {
        let mut timing = self.timing.lock().unwrap();
        timing.accumulated = timing.elapsed(qpc_100ns());
        timing.interval = Interval::Stopped;
        self.changed.notify_all();
        timing.accumulated
    }

    /// One waiter per recording, independent of frame delivery and overlay polling.
    pub fn wait_for_limit(&self) -> bool {
        let mut timing = self.timing.lock().unwrap();
        while !matches!(timing.interval, Interval::Stopped) {
            let left = timing.limit - timing.elapsed(qpc_100ns());
            if left.is_zero() {
                return true;
            }
            timing = if matches!(timing.interval, Interval::Paused) {
                self.changed.wait(timing).unwrap()
            } else {
                self.changed.wait_timeout(timing, left).unwrap().0
            };
        }
        false
    }
}

enum Destination {
    Gif(Pipeline),
    Replay(Replay),
}

impl Destination {
    fn push(&mut self, frame: RgbaFrame, at: Duration) -> Result<(), String> {
        match self {
            Self::Gif(p) => p.push(frame, at),
            Self::Replay(r) => r.push(frame, at),
        }
    }

    fn finish(self, stop: Duration, stamp: Stamp) -> Result<Finished, String> {
        match self {
            Self::Gif(p) => p.finish(stop, stamp),
            Self::Replay(r) => r.finish(stop, stamp),
        }
    }
}

/// Rectangles have already been checked against the crop. Apply them before
/// sharing a frame with the effects worker, the encoder or the replay history.
fn redact(frame: &mut RgbaFrame, masks: &[MonitorRect]) {
    let stride = frame.width as usize;
    let pixels = frame.data.as_chunks_mut::<4>().0;
    for mask in masks {
        for y in mask.y..mask.bottom() {
            let start = y as usize * stride + mask.x as usize;
            pixels[start..start + mask.w as usize].fill([0, 0, 0, 255]);
        }
    }
}

/// The borrowed, padded GPU readback never leaves this call. No raw scratch
/// buffer survives the callback, even when the crop width is unaligned.
fn owned_crop(
    r: MonitorRect,
    src: &[u8],
    pitch: usize,
    masks: &[MonitorRect],
) -> Result<RgbaFrame, String> {
    let row = r.w as usize * 4;
    if pitch < row || pitch == 0 || src.len() / pitch < r.h as usize {
        return Err("Windows returned an incomplete frame".into());
    }
    let mut data = Vec::with_capacity(row * r.h as usize);
    for line in src.chunks_exact(pitch).take(r.h as usize) {
        data.extend_from_slice(&line[..row]);
    }
    for px in data.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    let mut frame = RgbaFrame {
        width: r.w,
        height: r.h,
        data,
    };
    redact(&mut frame, masks);
    Ok(frame)
}

struct Shared {
    pipeline: Option<Destination>,
    masks: Vec<MonitorRect>,
    /// When effects are enabled, a timer samples the latest owned crop.
    /// Plain recordings keep using the original frame timestamps directly.
    with_effects: bool,
    latest: Option<Arc<RgbaFrame>>,
    rect: MonitorRect,
    clock: Arc<Clock>,
    error: Option<String>,
    frames: u64,
    notify: Notify,
}

impl Shared {
    fn fail(&mut self, msg: String) {
        if self.error.is_none() {
            self.error = Some(msg.clone());
            // Discard what was recorded: no GIF from a failed capture.
            self.pipeline = None;
            (self.notify)(msg);
        }
    }
}

struct Handler {
    shared: Arc<Mutex<Shared>>,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Arc<Mutex<Shared>>;
    type Error = String;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { shared: ctx.flags })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let Ok(mut s) = self.shared.lock() else {
            return Ok(());
        };
        if s.pipeline.is_none() {
            return Ok(());
        }
        let r = s.rect;
        if r.right() > frame.width() || r.bottom() > frame.height() {
            s.fail("the monitor resolution changed during recording".into());
            return Ok(());
        }
        let ts = frame.timestamp().ok().map(|t| t.Duration);
        let Some(t) = s.clock.timing.lock().unwrap().frame_time(ts) else {
            return Ok(());
        };
        let mut buf = match frame.buffer_crop(r.x, r.y, r.right(), r.bottom()) {
            Ok(b) => b,
            Err(e) => {
                s.fail(format!("failed to read frame: {e}"));
                return Ok(());
            }
        };
        let pitch = buf.row_pitch() as usize;
        let crop = owned_crop(r, buf.as_raw_buffer(), pitch, &s.masks);
        drop(buf);
        let frame = match crop {
            Ok(frame) => frame,
            Err(e) => {
                s.fail(e);
                return Ok(());
            }
        };
        s.frames += 1;
        if s.with_effects {
            s.latest = Some(Arc::new(frame));
            return Ok(());
        }
        let result = s.pipeline.as_mut().map(|p| p.push(frame, t));
        if let Some(Err(e)) = result {
            s.fail(e);
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        if let Ok(mut s) = self.shared.lock() {
            s.fail("capture was stopped by the system (monitor disconnected?)".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct CaptureOptions {
    pub fps: u32,
    pub cursor: bool,
    pub demo: DemoOptions,
    pub masks: Vec<MonitorRect>,
    pub replay_secs: Option<u32>,
}

/// A recording in progress.
pub struct Recording {
    painter: Option<JoinHandle<()>>,
    control: Option<CaptureControl<Handler, String>>,
    shared: Arc<Mutex<Shared>>,
    pub(crate) clock: Arc<Clock>,
}

impl Recording {
    /// Starts capturing monitor `target.hmonitor`, recording only `target.rect`.
    /// Blocks until capture starts (call outside the UI thread).
    pub fn start(
        target: Target,
        opts: CaptureOptions,
        dir: &Path,
        unique: u64,
        notify: Notify,
    ) -> Result<Self, String> {
        Self::start_limited(target, opts, dir, unique, notify, Duration::MAX)
    }

    pub(crate) fn start_limited(
        target: Target,
        opts: CaptureOptions,
        dir: &Path,
        unique: u64,
        notify: Notify,
        limit: Duration,
    ) -> Result<Self, String> {
        let current = monitor_geometry(target.hmonitor)
            .ok_or("the selected monitor is no longer available")?;
        if current != target.monitor {
            return Err("monitor configuration changed; select again".into());
        }
        let r = target.rect;
        if !r.fits(current.size) {
            return Err("the selection is outside the monitor".into());
        }
        validate_masks(r, &opts.masks)?;
        let cfg = PipelineConfig::new(r.w, r.h, opts.fps);
        if u64::from(r.w) * u64::from(r.h) * 4 > cfg.queue_budget as u64 {
            return Err(
                "The selection exceeds the capture memory budget. Select a smaller area.".into(),
            );
        }
        let limit = if opts.replay_secs.is_some() {
            Duration::MAX
        } else {
            limit
        };
        let timing = Arc::new(Mutex::new(Timing::new(qpc_100ns(), limit)));
        let (pipeline, written) = if let Some(seconds) = opts.replay_secs {
            let timer = timing.clone();
            let r = Replay::with_clock(dir, unique, cfg, seconds, move || {
                timer.lock().unwrap().elapsed(qpc_100ns())
            })?;
            (Destination::Replay(r), Arc::default())
        } else {
            let p = Pipeline::new(dir, unique, cfg)?;
            let written = p.written();
            (Destination::Gif(p), written)
        };
        let clock = Arc::new(Clock {
            written,
            timing,
            changed: Condvar::new(),
        });
        let shared = Arc::new(Mutex::new(Shared {
            pipeline: Some(pipeline),
            with_effects: opts.demo.enabled(),
            latest: None,
            rect: r,
            clock: clock.clone(),
            error: None,
            frames: 0,
            masks: opts.masks,
            notify,
        }));
        let monitor = Monitor::from_raw_hmonitor(target.hmonitor as *mut _);
        let cursor = if opts.cursor {
            CursorCaptureSettings::WithCursor
        } else {
            CursorCaptureSettings::WithoutCursor
        };
        let settings = |border| {
            Settings::new(
                monitor,
                cursor,
                border,
                SecondaryWindowSettings::Default,
                MinimumUpdateIntervalSettings::Default,
                DirtyRegionSettings::Default,
                ColorFormat::Rgba8,
                shared.clone(),
            )
        };
        // No yellow border when the system allows it; otherwise, with the default.
        let control = Handler::start_free_threaded(settings(DrawBorderSettings::WithoutBorder))
            .or_else(|_| Handler::start_free_threaded(settings(DrawBorderSettings::Default)))
            .map_err(|e| format!("could not start capture: {e}"))?;
        // The clock starts when capture is actually active; frames composed before
        // that (the initial frame) appear from zero.
        clock.timing.lock().unwrap().interval = Interval::Initial(qpc_100ns());
        let mut recording = Self {
            control: Some(control),
            painter: None,
            shared,
            clock,
        };
        if opts.demo.enabled() {
            let demo = Demo::new(target, opts.demo)?;
            let state = recording.shared.clone();
            let timer = recording.clock.clone();
            recording.painter = Some(
                thread::Builder::new()
                    .name("grif-effects".into())
                    .spawn(move || paint_recording(state, timer, demo, opts.fps))
                    .map_err(|e| format!("Cannot start demonstration effects: {e}"))?,
            );
        }
        Ok(recording)
    }

    pub fn frames_seen(&self) -> u64 {
        self.shared.lock().map(|s| s.frames).unwrap_or(0)
    }

    /// Stops now (without waiting for a new frame), finalizes and publishes the GIF. Blocks until done.
    pub fn stop(mut self, stamp: Stamp) -> Result<Finished, String> {
        let stop = self.clock.stop();
        if let Some(painter) = self.painter.take() {
            painter
                .join()
                .map_err(|_| "The demonstration worker stopped unexpectedly")?;
        }
        if let Some(c) = self.control.take() {
            let _ = c.stop();
        }
        let (pipeline, error) = {
            let mut s = self
                .shared
                .lock()
                .map_err(|_| "capture state is corrupted")?;
            (s.pipeline.take(), s.error.clone())
        };
        if let Some(e) = error {
            return Err(e);
        }
        let pipeline = pipeline.ok_or("recording has no data")?;
        pipeline.finish(stop, stamp)
    }
}

impl Drop for Recording {
    /// Cancellation: stops capture and discards the temp file.
    fn drop(&mut self) {
        self.clock.stop();
        if let Some(worker) = self.painter.take() {
            let _ = worker.join();
        }
        if let Some(c) = self.control.take() {
            let _ = c.stop();
        }
        if let Ok(mut s) = self.shared.lock() {
            s.pipeline = None;
        }
    }
}

/// WGC may be completely silent on a static desktop. Drive the animations from the
/// session clock, outside both the UI thread and the Windows capture callback.
fn paint_recording(shared: Arc<Mutex<Shared>>, clock: Arc<Clock>, mut demo: Demo, fps: u32) {
    let period = Duration::from_secs_f64(1.0 / f64::from(fps.clamp(1, 50)));
    let mut next = Instant::now();
    let mut active = None;
    let mut emitted = false;
    loop {
        let timing = clock.timing.lock().unwrap();
        if timing.interval == Interval::Stopped {
            break;
        }
        if timing.interval == Interval::Paused {
            drop(timing);
            demo.pause();
            active = None;
            let _guard = clock
                .changed
                .wait_while(clock.timing.lock().unwrap(), |t| {
                    t.interval == Interval::Paused
                })
                .unwrap();
            continue;
        }
        if let Some(wait) = next.checked_duration_since(Instant::now()) {
            let _timeout = clock.changed.wait_timeout(timing, wait).unwrap();
            continue;
        }
        let interval = timing.interval;
        let time = timing.frame_time(Some(qpc_100ns()));
        drop(timing);
        if active != Some(interval) {
            // A quick pause + resume may finish in less than one render period.
            if active.is_some() {
                demo.pause();
            }
            if let Err(e) = demo.resume() {
                shared.lock().unwrap().fail(e);
                return;
            }
            active = Some(interval);
        }
        next = Instant::now() + period;
        let Some(time) = time else {
            continue;
        };
        let latest = shared.lock().unwrap().latest.clone();
        let Some(latest) = latest else {
            continue;
        };
        let mut rendered = (*latest).clone();
        demo.apply(&mut rendered, time);
        let mut state = shared.lock().unwrap();
        if clock.timing.lock().unwrap().interval != interval {
            continue;
        }
        // Effects may move pixels during zoom. Keep the original screen area covered too.
        redact(&mut rendered, &state.masks);
        let Some(pipe) = state.pipeline.as_mut() else {
            return;
        };
        if let Err(error) = pipe.push(rendered, time) {
            state.fail(error);
            return;
        }
        emitted = true;
    }
    // Stop can beat the first tick, especially at one FPS.
    if !emitted {
        let mut state = shared.lock().unwrap();
        if let Some(latest) = state.latest.take()
            && let Some(pipeline) = state.pipeline.as_mut()
            && let Err(error) = pipeline.push(Arc::unwrap_or_clone(latest), Duration::ZERO)
        {
            state.fail(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: i64 = 10_000_000;

    #[test]
    fn redactions_precede_both_outputs_and_do_not_include_row_padding() {
        let rect = MonitorRect {
            x: 25,
            y: 50,
            w: 13,
            h: 12,
        };
        let masks = [MonitorRect {
            x: 8,
            y: 7,
            w: 5,
            h: 5,
        }];
        validate_masks(rect, &masks).unwrap();
        let row = [&[120u8, 100, 3, 0].repeat(13)[..], &[255u8; 12]].concat();
        let mut private = row.repeat(12);
        let first = owned_crop(rect, &private, 64, &masks).unwrap();
        for y in 7..12 {
            private[y * 64 + 32..y * 64 + 52].fill(194);
        }
        let second = owned_crop(rect, &private, 64, &masks).unwrap();
        assert_eq!(
            first, second,
            "secret changes must not affect captured data"
        );
        assert_eq!(&second.data[second.bytes() - 4..], &[0, 0, 0, 255]);
        assert_eq!(&second.data[52..56], &[120, 100, 3, 255]);
        assert!(owned_crop(rect, &private, 51, &masks).is_err());
        assert!(validate_masks(rect, &[MonitorRect { x: 9, ..masks[0] }]).is_err());
    }

    #[test]
    fn paused_and_delayed_frames_never_enter_the_gif() {
        let dir = std::env::temp_dir().join(format!("grif-active-time-{}", std::process::id()));
        let mut pipeline = Pipeline::new(&dir, 1, PipelineConfig::new(8, 8, 15)).unwrap();
        let mut timing = Timing::new(SECOND, Duration::from_secs(60));
        let mut frame = |clock: &Timing, at: i64, value: u8| {
            if let Some(t) = clock.frame_time(Some(at * SECOND)) {
                pipeline
                    .push(
                        RgbaFrame {
                            width: 8,
                            height: 8,
                            data: (0..64).flat_map(|_| [value, value, value, 255]).collect(),
                        },
                        t,
                    )
                    .unwrap();
            }
        };
        frame(&timing, 1, 0);
        timing.set_paused(true, 3 * SECOND);
        frame(&timing, 5, 80);
        timing.set_paused(false, 10 * SECOND);
        frame(&timing, 9, 128);
        assert!(timing.frame_time(None).is_none());
        frame(&timing, 11, 255);
        timing.set_paused(true, 15 * SECOND);
        // Save much later, still paused, with no frames after the last change.
        let saved = pipeline
            .finish(timing.elapsed(120 * SECOND), local_stamp())
            .unwrap();
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = opts
            .read_info(std::fs::File::open(&saved.path).unwrap())
            .unwrap();
        let mut actual = vec![];
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            actual.push((frame.delay, frame.buffer[0]));
        }
        assert_eq!(actual, [(300, 0), (400, 255)]);
        drop(decoder);
        std::fs::remove_file(saved.path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn limit_counts_only_active_intervals_and_caps_a_delayed_stop() {
        let mut clock = Timing::new(0, Duration::from_secs(5));
        clock.set_paused(true, SECOND);
        clock.set_paused(false, 11 * SECOND);
        clock.set_paused(true, 13 * SECOND);
        assert_eq!(clock.elapsed(100 * SECOND), Duration::from_secs(3));
        clock.set_paused(false, 100 * SECOND);
        assert_eq!(
            clock.frame_time(Some(101 * SECOND)),
            Some(Duration::from_secs(4))
        );
        assert_eq!(clock.frame_time(Some(102 * SECOND)), None);
        assert_eq!(clock.elapsed(120 * SECOND), Duration::from_secs(5));
    }
}
