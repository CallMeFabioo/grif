//! Small Win32 integrations that do not belong to capture.

use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

/// Coordinates in physical pixels (Rune/winit also does this when opening windows).
pub fn enable_dpi_awareness() {
    // SAFETY: no pointers; fails if already set, which is acceptable.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

use std::path::Path;

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

/// Cursor position in global physical pixels.
pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: pointer to a local POINT.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Opens with the default application (file) or in Explorer (folder).
pub fn open_path(path: &Path) {
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: strings valid for the duration of the call.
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

/// Opens the folder in Explorer with the file selected.
pub fn reveal_path(path: &Path) {
    let _ = std::process::Command::new("explorer.exe")
        .arg(format!("/select,{}", path.display()))
        .spawn();
}
