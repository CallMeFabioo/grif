//! Hit-test the desktop behind Grif without moving, hiding or activating windows.
use windows::Win32::Foundation::{FALSE, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetShellWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible,
};
use windows::core::BOOL;

use crate::geometry::{MonitorGeometry, MonitorRect};

struct Hit {
    point: (i32, i32),
    shell: HWND,
    frame: Option<RECT>,
}

pub(super) fn at(monitor: MonitorGeometry, point: (i32, i32)) -> Option<MonitorRect> {
    // SAFETY: EnumWindows calls visit synchronously, with a live, exclusive Hit pointer.
    let mut hit = Hit {
        point,
        shell: unsafe { GetShellWindow() },
        frame: None,
    };
    // Stopping at the first hit makes EnumWindows return false as well.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM((&raw mut hit) as isize)) };
    clip(monitor, hit.frame?)
}

fn contains(r: RECT, (x, y): (i32, i32)) -> bool {
    r.left <= x && x < r.right && r.top <= y && y < r.bottom
}

unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: at passes a valid exclusive pointer for the duration of this enumeration.
    let hit = unsafe { &mut *(data.0 as *mut Hit) };
    let mut frame = RECT::default();
    let mut pid = 0;
    let mut cloaked = 0u32;
    let mut class = [0u16; 64];
    // SAFETY: candidate handle from EnumWindows, stack buffers of the required types and sizes.
    unsafe {
        if hwnd == hit.shell
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || GetWindowRect(hwnd, &mut frame).is_err()
            || !contains(frame, hit.point)
            || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0
            || pid == std::process::id()
        {
            return TRUE;
        }
        let len = GetClassNameW(hwnd, &mut class) as usize;
        if class[..len].iter().copied().eq("WorkerW".encode_utf16())
            || class[..len].iter().copied().eq("Progman".encode_utf16())
        {
            return TRUE;
        }
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .is_err()
            || cloaked != 0
            || DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut frame).cast(),
                size_of::<RECT>() as u32,
            )
            .is_err()
            || !contains(frame, hit.point)
        {
            return TRUE;
        }
    }
    hit.frame = Some(frame);
    FALSE
}

/// DWM returns global physical edges. Clip before converting into unsigned monitor pixels.
fn clip(m: MonitorGeometry, frame: RECT) -> Option<MonitorRect> {
    let local = |edge: i32, origin: i32, size: u32| {
        (i64::from(edge) - i64::from(origin)).clamp(0, i64::from(size)) as u32
    };
    let (x, y) = m.origin;
    let (w, h) = m.size;
    let a = (local(frame.left, x, w), local(frame.top, y, h));
    let b = (local(frame.right, x, w), local(frame.bottom, y, h));
    (a.0 < b.0 && a.1 < b.1).then(|| MonitorRect::between(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanning_window_uses_only_visible_pixels_on_the_selected_monitor() {
        let m = MonitorGeometry {
            origin: (-1920, -200),
            size: (1920, 1080),
            scale: 1.5,
        };
        let mut frame = RECT {
            left: -500,
            top: -220,
            right: 300,
            bottom: 550,
        };
        assert_eq!(
            clip(m, frame),
            Some(MonitorRect {
                x: 1420,
                y: 0,
                w: 500,
                h: 750
            })
        );
        frame.left = 0;
        assert_eq!(clip(m, frame), None);
    }
}
