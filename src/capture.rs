//! Captura Windows (Windows Graphics Capture via `windows-capture`).
//!
//! - O monitor é identificado pelo `HMONITOR` nativo.
//! - O recorte acontece no callback: só os pixels da seleção saem dele, como `RgbaFrame` próprio.
//! - O `Frame` da API nunca sai do callback/thread de captura.
//! - Parar não depende de um novo frame: o instante da parada é lido do relógio (QPC) e o
//!   último frame pendente dura até ele.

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

/// Relógio do sistema em unidades de 100 ns, a mesma base de `SystemRelativeTime` dos frames.
pub fn qpc_100ns() -> i64 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: ponteiros válidos para i64 locais.
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    (i128::from(c) * 10_000_000 / i128::from(f.max(1))) as i64
}

/// Geometria física de um monitor pelo `HMONITOR`. `None` se ele não existe mais.
pub fn monitor_geometry(hmonitor: isize) -> Option<MonitorGeometry> {
    let h = HMONITOR(hmonitor as *mut _);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` tem cbSize correto; um HMONITOR inválido apenas falha.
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
    // SAFETY: saídas são u32 locais.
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

/// Monitor que contém o ponto em pixels físicos globais.
pub fn monitor_at(x: i32, y: i32) -> Option<isize> {
    // SAFETY: chamada sem ponteiros.
    let h = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
    (!h.is_invalid()).then_some(h.0 as isize)
}

/// Data/hora local para o nome do arquivo.
pub fn local_stamp() -> Stamp {
    // SAFETY: sem ponteiros de entrada.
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

/// Avisos assíncronos da captura para o controlador.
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
            // Descarta o que foi gravado: não há GIF de uma captura que falhou.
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
            s.fail("a resolução do monitor mudou durante a gravação".into());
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
                s.fail(format!("falha ao ler o frame: {e}"));
                return Ok(());
            }
        };
        let mut scratch = std::mem::take(&mut s.scratch);
        let mut data = buf.as_nopadding_buffer(&mut scratch).to_vec();
        s.scratch = scratch;
        // A área de trabalho pode ter alfa indefinido; o GIF é opaco.
        for px in data.chunks_exact_mut(4) {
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
            s.fail("a captura foi encerrada pelo sistema (monitor desconectado?)".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CaptureOptions {
    pub fps: u32,
    pub cursor: bool,
}

/// Uma gravação em andamento.
pub struct Recording {
    control: Option<CaptureControl<Handler, String>>,
    shared: Arc<Mutex<Shared>>,
}

impl Recording {
    /// Inicia a captura do monitor `target.hmonitor`, gravando somente `target.rect`.
    /// Bloqueia até a captura começar (chamar fora da thread da interface).
    pub fn start(
        target: Target,
        opts: CaptureOptions,
        dir: &Path,
        unique: u64,
        notify: Notify,
    ) -> Result<Self, String> {
        let current = monitor_geometry(target.hmonitor)
            .ok_or("o monitor selecionado não está mais disponível")?;
        if current.size != target.monitor.size || current.origin != target.monitor.origin {
            return Err("a configuração do monitor mudou; selecione novamente".into());
        }
        let r = target.rect;
        if r.w == 0 || r.h == 0 || r.right() > current.size.0 || r.bottom() > current.size.1 {
            return Err("a seleção está fora do monitor".into());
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
        // Sem a borda amarela quando o sistema permite; senão, com o padrão.
        let control = Handler::start_free_threaded(settings(DrawBorderSettings::WithoutBorder))
            .or_else(|_| Handler::start_free_threaded(settings(DrawBorderSettings::Default)))
            .map_err(|e| format!("não foi possível iniciar a captura: {e}"))?;
        // O relógio começa quando a captura está de fato ativa; frames compostos antes
        // disso (o frame inicial) aparecem a partir do zero.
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

    /// Para agora (sem esperar frame novo), finaliza e publica o GIF. Bloqueia até o fim.
    pub fn stop(mut self, stamp: Stamp) -> Result<Finished, String> {
        let stop_100ns = qpc_100ns();
        if let Some(c) = self.control.take() {
            let _ = c.stop();
        }
        let (pipeline, start, error) = {
            let mut s = self
                .shared
                .lock()
                .map_err(|_| "estado da captura corrompido")?;
            (s.pipeline.take(), s.start_100ns, s.error.clone())
        };
        if let Some(e) = error {
            return Err(e);
        }
        let pipeline = pipeline.ok_or("a gravação não tem dados")?;
        let stop = Duration::from_nanos(((stop_100ns - start).max(0) as u64) * 100);
        pipeline.finish(stop, stamp)
    }
}

impl Drop for Recording {
    /// Cancelamento: para a captura e descarta o temporário.
    fn drop(&mut self) {
        if let Some(c) = self.control.take() {
            let _ = c.stop();
        }
        if let Ok(mut s) = self.shared.lock() {
            s.pipeline = None;
        }
    }
}
