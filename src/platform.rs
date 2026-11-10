//! Pequenas integrações Win32 que não pertencem à captura.

use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

/// Coordenadas em pixels físicos (o Rune/winit também faz isso ao abrir janelas).
pub fn enable_dpi_awareness() {
    // SAFETY: sem ponteiros; falha se já definido, o que é aceitável.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}
