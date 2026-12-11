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

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_ANY, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};

use crate::ui::settings_ui::Autostart;

/// The per-user key Windows reads at sign-in, and the value the installer's "Start Grif with
/// Windows" task writes (`packaging/windows/grif.iss`, removed again on uninstall).
const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("Grif");

/// The `Run` command for `exe`: its path in quotes, as the installer writes it.
pub fn run_command(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Start with Windows through `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Grif`,
/// pointing at the running executable. Per user, so no administrator rights.
pub struct RunAtSignIn;

impl Autostart for RunAtSignIn {
    fn enabled(&self) -> bool {
        // SAFETY: constant strings; no output buffers, only whether the value exists.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                RRF_RT_ANY,
                None,
                None,
                None,
            )
        }
        .is_ok()
    }

    fn set(&self, on: bool) -> Result<(), String> {
        if !on {
            // SAFETY: constant strings.
            let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE) };
            return if status.is_ok() || status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!(
                    "Could not turn off Start with Windows: {}",
                    status.to_hresult().message()
                ))
            };
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("Could not find grif.exe to start with Windows: {e}"))?;
        let command: Vec<u16> = run_command(&exe)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let bytes = u32::try_from(command.len() * 2).map_err(|_| "grif.exe's path is too long")?;
        // SAFETY: `command` is a NUL-terminated UTF-16 string of `bytes` bytes, alive for the call.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                bytes,
            )
        };
        status
            .ok()
            .map_err(|e| format!("Could not turn on Start with Windows: {}", e.message()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_command_quotes_the_path_like_the_installer() {
        let exe = Path::new(r"C:\Users\Some One\AppData\Local\Programs\Grif\grif.exe");
        assert_eq!(
            run_command(exe),
            r#""C:\Users\Some One\AppData\Local\Programs\Grif\grif.exe""#
        );
    }
}
