//! Janela de teste com padrão conhecido (GDI, cores exatas), usada pela prova ponta a ponta.
//!
//! `cargo run --example fixture -- X Y W H PERIODO_MS ESTATICO_APOS_MS`
//! Pinta a cor `PALETA[(t / PERIODO) % 6]`; depois de `ESTATICO_APOS_MS` congela a cor atual
//! (tela estática). Fecha sozinha após 60 s ou com Esc.

use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub const PALETA: [[u8; 3]; 6] = [
    [230, 30, 30],
    [30, 200, 60],
    [30, 80, 230],
    [240, 220, 20],
    [200, 40, 220],
    [20, 210, 220],
];

static mut START: Option<Instant> = None;
static mut PERIOD: u128 = 500;
static mut STATIC_AFTER: u128 = u128::MAX;

fn color_now() -> [u8; 3] {
    // SAFETY: só a thread da janela acessa.
    let (start, period, stat) = unsafe { (START, PERIOD, STATIC_AFTER) };
    let ms = start
        .map(|s| s.elapsed().as_millis())
        .unwrap_or(0)
        .min(stat);
    PALETA[((ms / period) % 6) as usize]
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let [r, g, b] = color_now();
                let brush = CreateSolidBrush(COLORREF(
                    u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16,
                ));
                FillRect(hdc, &rc, brush);
                let _ = DeleteObject(brush.into());
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_TIMER => {
                // Depois de congelar, não repinta: a tela fica realmente estática (sem frames novos).
                let ms = START.map(|s| s.elapsed().as_millis()).unwrap_or(0);
                if ms <= STATIC_AFTER.saturating_add(100) {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                if START.map(|s| s.elapsed().as_secs() > 60).unwrap_or(false) {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == 0x1B => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn main() {
    let a: Vec<i64> = std::env::args()
        .skip(1)
        .filter_map(|s| s.parse().ok())
        .collect();
    let get = |i: usize, d: i64| a.get(i).copied().unwrap_or(d);
    let (x, y, w, h) = (get(0, 200), get(1, 200), get(2, 320), get(3, 240));
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        PERIOD = get(4, 500).max(1) as u128;
        STATIC_AFTER = get(5, i64::MAX) as u128;
        let inst = GetModuleHandleW(None).unwrap();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            lpszClassName: w!("RecorteGifFixture"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("RecorteGifFixture"),
            w!("Recorte GIF fixture"),
            WS_POPUP | WS_VISIBLE,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .unwrap();
        START = Some(Instant::now());
        SetTimer(Some(hwnd), 1, 16, None);
        println!("fixture pronta");
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
