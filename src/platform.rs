//! Pequenas integrações Win32 que não pertencem à captura.

use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

/// Coordenadas em pixels físicos (o Rune/winit também faz isso ao abrir janelas).
pub fn enable_dpi_awareness() {
    // SAFETY: sem ponteiros; falha se já definido, o que é aceitável.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

use std::path::Path;

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

/// Posição do cursor em pixels físicos globais.
pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: ponteiro para POINT local.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Abre com o aplicativo padrão (arquivo) ou no Explorer (pasta).
pub fn open_path(path: &Path) {
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: strings válidas durante a chamada.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &file,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Abre a pasta no Explorer com o arquivo selecionado.
pub fn reveal_path(path: &Path) {
    let _ = std::process::Command::new("explorer.exe")
        .arg(format!("/select,{}", path.display()))
        .spawn();
}
