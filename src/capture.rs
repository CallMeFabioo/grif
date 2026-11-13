//! Windows capture (Windows Graphics Capture via `windows-capture`).
//!
//! - The monitor is identified by its native `HMONITOR`.
//! - Cropping happens in the callback: only the selection's pixels leave it, as an owned `RgbaFrame`.
//! - The API's `Frame` never leaves the capture callback/thread.
//! - Stopping does not depend on a new frame: the stop instant is read from the clock (QPC) and
//!   the last pending frame lasts until then.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

use crate::encoder::RgbaFrame;
use crate::geometry::{MonitorGeometry, MonitorRect};
use crate::output::Stamp;
use crate::pipeline::{Finished, Pipeline, PipelineConfig};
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

struct Shared {
    pipeline: Option<Pipeline>,
    rect: MonitorRect,
    start_100ns: i64,
    error: Option<String>,
    frames: u64,
    scratch: Vec<u8>,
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
        let ts = frame
            .timestamp()
            .map(|t| t.Duration)
            .unwrap_or_else(|_| qpc_100ns());
        let t = Duration::from_nanos(((ts - s.start_100ns).max(0) as u64) * 100);
        let buf = match frame.buffer_crop(r.x, r.y, r.right(), r.bottom()) {
            Ok(b) => b,
            Err(e) => {
                s.fail(format!("failed to read frame: {e}"));
                return Ok(());
            }
        };
        let mut scratch = std::mem::take(&mut s.scratch);
        let mut data = buf.as_nopadding_buffer(&mut scratch).to_vec();
        s.scratch = scratch;
        // The desktop may have undefined alpha; the GIF is opaque.
        for px in data.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        drop(buf);
        s.frames += 1;
        let frame = RgbaFrame {
            width: r.w,
            height: r.h,
            data,
        };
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

#[derive(Clone, Copy, Debug)]
pub struct CaptureOptions {
    pub fps: u32,
    pub cursor: bool,
}

/// A recording in progress.
pub struct Recording {
    control: Option<CaptureControl<Handler, String>>,
    shared: Arc<Mutex<Shared>>,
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
        let current = monitor_geometry(target.hmonitor)
            .ok_or("the selected monitor is no longer available")?;
        if current.size != target.monitor.size || current.origin != target.monitor.origin {
            return Err("monitor configuration changed; select again".into());
        }
        let r = target.rect;
        if r.w == 0 || r.h == 0 || r.right() > current.size.0 || r.bottom() > current.size.1 {
            return Err("the selection is outside the monitor".into());
        }
        let pipeline = Pipeline::new(dir, unique, PipelineConfig::new(r.w, r.h, opts.fps))?;
        let shared = Arc::new(Mutex::new(Shared {
            pipeline: Some(pipeline),
            rect: r,
            start_100ns: qpc_100ns(),
            error: None,
            frames: 0,
            scratch: Vec::new(),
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
        if let Ok(mut s) = shared.lock() {
            s.start_100ns = qpc_100ns();
        }
        Ok(Self {
            control: Some(control),
            shared,
        })
    }

    pub fn frames_seen(&self) -> u64 {
        self.shared.lock().map(|s| s.frames).unwrap_or(0)
    }

    /// Stops now (without waiting for a new frame), finalizes and publishes the GIF. Blocks until done.
    pub fn stop(mut self, stamp: Stamp) -> Result<Finished, String> {
        let stop_100ns = qpc_100ns();
        if let Some(c) = self.control.take() {
            let _ = c.stop();
        }
        let (pipeline, start, error) = {
            let mut s = self
                .shared
                .lock()
                .map_err(|_| "capture state is corrupted")?;
            (s.pipeline.take(), s.start_100ns, s.error.clone())
        };
        if let Some(e) = error {
            return Err(e);
        }
        let pipeline = pipeline.ok_or("recording has no data")?;
        let stop = Duration::from_nanos(((stop_100ns - start).max(0) as u64) * 100);
        pipeline.finish(stop, stamp)
    }
}

impl Drop for Recording {
    /// Cancellation: stops capture and discards the temp file.
    fn drop(&mut self) {
        if let Some(c) = self.control.take() {
            let _ = c.stop();
        }
        if let Ok(mut s) = self.shared.lock() {
            s.pipeline = None;
        }
    }
}
