//! End-to-end test on real Windows: drives `grif.exe` like a user,
//! with synthetic keyboard and mouse input (`SendInput`), over a fixture window with known colors,
//! and verifies the resulting GIFs.
//!
//! `cargo build --examples && cargo build && target/debug/examples/e2e.exe`
//!
//! Moves the mouse and presses `ctrl+alt+g`/Esc: do not use the computer while it runs (~2 min).
//! Quit any other Grif first. The main suite needs one display. Section 3 repeats on
//! a secondary display when available, unless --primary-only is passed.
//! Results are in `proof/e2e/` (GIFs, screenshots, and `REPORT.md`).

#[path = "e2e/advanced.rs"]
mod advanced;

use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use grif::geometry::MonitorGeometry;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetCursorPos, GetWindowRect, SetCursorPos,
};
use windows_capture::monitor::Monitor;

const PALETTE: [[u8; 3]; 6] = [
    [230, 30, 30],
    [30, 200, 60],
    [30, 80, 230],
    [240, 220, 20],
    [200, 40, 220],
    [20, 210, 220],
];
const COLOR_NAMES: [&str; 6] = ["red", "green", "blue", "yellow", "magenta", "cyan"];

// ---------- synthetic input ----------

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                ..Default::default()
            },
        },
    }
}

fn send(inputs: &[INPUT]) {
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
}

fn chord(mods: &[VIRTUAL_KEY], k: VIRTUAL_KEY) {
    let mut down: Vec<INPUT> = mods.iter().map(|m| key(*m, false)).collect();
    down.push(key(k, false));
    send(&down);
    std::thread::sleep(Duration::from_millis(40));
    let mut up = vec![key(k, true)];
    up.extend(mods.iter().rev().map(|m| key(*m, true)));
    send(&up);
}

fn hotkey() {
    chord(&[VK_CONTROL, VK_MENU], VIRTUAL_KEY(b'G' as u16));
}

fn esc() {
    send(&[key(VK_ESCAPE, false)]);
    std::thread::sleep(Duration::from_millis(30));
    send(&[key(VK_ESCAPE, true)]);
}

fn mouse(flags: MOUSE_EVENT_FLAGS) {
    send(&[INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    }]);
}

fn move_to(x: i32, y: i32) {
    unsafe {
        let _ = SetCursorPos(x, y);
    }
    // A zero relative movement generates WM_MOUSEMOVE for the window under the cursor.
    mouse(MOUSEEVENTF_MOVE);
}

// Pin each button event to the center of the requested physical pixel. Unlike
// SetCursorPos followed by a separate button event this is a single input.
fn drag_button((x, y): (i32, i32), button: MOUSE_EVENT_FLAGS) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };
    let normalized = |point, origin, extent| unsafe {
        let offset = point - GetSystemMetrics(origin);
        ((f64::from(offset) + 0.5) * 65536.0 / f64::from(GetSystemMetrics(extent))) as i32
    };
    send(&[INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: normalized(x, SM_XVIRTUALSCREEN, SM_CXVIRTUALSCREEN),
                dy: normalized(y, SM_YVIRTUALSCREEN, SM_CYVIRTUALSCREEN),
                dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | button,
                ..Default::default()
            },
        },
    }]);
}

fn drag(from: (i32, i32), to: (i32, i32)) {
    move_to(from.0, from.1);
    std::thread::sleep(Duration::from_millis(120));
    drag_button(from, MOUSEEVENTF_LEFTDOWN);
    std::thread::sleep(Duration::from_millis(60));
    let steps = 20;
    for i in 1..=steps {
        let x = from.0 + (to.0 - from.0) * i / steps;
        let y = from.1 + (to.1 - from.1) * i / steps;
        move_to(x, y);
        std::thread::sleep(Duration::from_millis(15));
    }
    std::thread::sleep(Duration::from_millis(60));
    drag_button(to, MOUSEEVENTF_LEFTUP);
    std::thread::sleep(Duration::from_millis(60));
}

fn click(x: i32, y: i32) {
    move_to(x, y);
    std::thread::sleep(Duration::from_millis(150));
    mouse(MOUSEEVENTF_LEFTDOWN);
    std::thread::sleep(Duration::from_millis(50));
    mouse(MOUSEEVENTF_LEFTUP);
}

// ---------- screenshots for the report (GDI) ----------

fn screenshot(path: &Path, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        let _ = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        GetDIBits(
            mem,
            bmp,
            0,
            h as u32,
            Some(px.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        let mut enc = png::Encoder::new(File::create(path).unwrap(), w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.write_header().unwrap().write_image_data(&px).unwrap();
    }
}

// ---------- native indicator window ----------

#[derive(Debug)]
#[allow(dead_code)]
struct NativeWindow {
    visible: bool,
    rect: (i32, i32, i32, i32),
    affinity: u32,
    /// WS_EX_TRANSPARENT: Rune enables this when the mouse is outside clickable regions.
    click_through: bool,
}

fn indicator_window() -> Option<NativeWindow> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GWL_EXSTYLE, GetWindowDisplayAffinity, GetWindowLongPtrW, GetWindowRect,
        IsWindowVisible, WS_EX_TRANSPARENT,
    };
    use windows::core::HSTRING;
    unsafe {
        let hwnd: HWND = FindWindowW(None, &HSTRING::from("Grif — Recording")).ok()?;
        let mut rc = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rc);
        let mut affinity = 0u32;
        let _ = GetWindowDisplayAffinity(hwnd, &mut affinity);
        Some(NativeWindow {
            visible: IsWindowVisible(hwnd).as_bool(),
            rect: (rc.left, rc.top, rc.right, rc.bottom),
            affinity,
            click_through: GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0,
        })
    }
}

/// Origin of the settings window's client area (physical pixels) and scale.
fn settings_window() -> Option<(i32, i32, f64)> {
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::HSTRING;
    unsafe {
        let hwnd = FindWindowW(None, &HSTRING::from("Grif — Settings")).ok()?;
        let mut p = POINT::default();
        let _ = ClientToScreen(hwnd, &mut p);
        Some((p.x, p.y, f64::from(GetDpiForWindow(hwnd)) / 96.0))
    }
}

/// Control positions (logical points), calculated by Rune's headless runtime
/// using the same view as the app.
fn settings_positions() -> Vec<(String, f32, f32)> {
    use grif::ui::settings_ui::{SIZE, SettingsUi, view};
    let ui = SettingsUi::new(
        grif::settings::Settings::default(),
        std::rc::Rc::new(|_: Option<&rune::Shortcut>| Ok(())),
        std::sync::Arc::new(|_| {}),
    );
    let env = rune::Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = rune::Runtime::new(ui, view, SIZE, env);
    rt.frame(0.0);
    ["fps/segment3", "shortcut"]
        .iter()
        .map(|k| {
            let (x, y) = rt.find(k).unwrap();
            (k.to_string(), x, y)
        })
        .collect()
}

// ---------- GIF verification ----------

#[derive(Debug)]
struct GifInfo {
    w: u16,
    h: u16,
    frames: u32,
    cs: u32,
    foreign_pct: f64,
    segments: Vec<(usize, u32)>,
}

fn nearest(px: &[u8]) -> (usize, i32) {
    PALETTE
        .iter()
        .enumerate()
        .map(|(i, c)| {
            (
                i,
                (0..3)
                    .map(|k| (i32::from(px[k]) - i32::from(c[k])).abs())
                    .max()
                    .unwrap(),
            )
        })
        .min_by_key(|x| x.1)
        .unwrap()
}

fn inspect(path: &Path, png_dir: Option<&Path>) -> GifInfo {
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let mut d = opts.read_info(File::open(path).unwrap()).unwrap();
    let (w, h) = (d.width(), d.height());
    let mut canvas = vec![0u8; w as usize * h as usize * 4];
    let (mut frames, mut cs, mut foreign, mut total) = (0u32, 0u32, 0u64, 0u64);
    let mut segments: Vec<(usize, u32)> = Vec::new();
    while let Some(f) = d.read_next_frame().unwrap() {
        for y in 0..f.height as usize {
            for x in 0..f.width as usize {
                let s = (y * f.width as usize + x) * 4;
                if f.buffer[s + 3] == 0 {
                    continue;
                }
                let dst = ((y + f.top as usize) * w as usize + x + f.left as usize) * 4;
                canvas[dst..dst + 4].copy_from_slice(&f.buffer[s..s + 4]);
            }
        }
        let mut votes = [0u64; 6];
        for px in canvas.as_chunks::<4>().0 {
            let (i, dist) = nearest(px);
            total += 1;
            if dist > 40 {
                foreign += 1;
            } else {
                votes[i] += 1;
            }
        }
        let c = (0..6).max_by_key(|&i| votes[i]).unwrap();
        match segments.last_mut() {
            Some((sc, d)) if *sc == c => *d += u32::from(f.delay),
            _ => segments.push((c, u32::from(f.delay))),
        }
        if let Some(dir) = png_dir
            && (frames % 10 == 0)
        {
            fs::create_dir_all(dir).unwrap();
            let mut enc = png::Encoder::new(
                File::create(dir.join(format!("frame-{frames:03}.png"))).unwrap(),
                u32::from(w),
                u32::from(h),
            );
            enc.set_color(png::ColorType::Rgba);
            enc.write_header()
                .unwrap()
                .write_image_data(&canvas)
                .unwrap();
        }
        frames += 1;
        cs += u32::from(f.delay);
    }
    GifInfo {
        w,
        h,
        frames,
        cs,
        foreign_pct: foreign as f64 * 100.0 / total.max(1) as f64,
        segments,
    }
}

// ---------- processes ----------

struct AppProc {
    child: Child,
    lines: Receiver<String>,
}

impl AppProc {
    fn start(exe: &Path, config: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(exe)
            .args(args)
            .env("GRIF_CONFIG", config)
            .env("GRIF_TRACE", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start Grif");
        let (tx, rx) = mpsc::channel();
        for stream in [
            Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>,
            Box::new(child.stderr.take().unwrap()),
        ] {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let _ = tx.send(line);
                }
            });
        }
        Self { child, lines: rx }
    }

    /// Waits for a line starting with `prefix`; saves the others in the log.
    fn wait_for(&self, prefix: &str, timeout: Duration, log: &mut Vec<String>) -> Option<String> {
        let end = Instant::now() + timeout;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    log.push(line.clone());
                    if line.starts_with(prefix) {
                        return Some(line);
                    }
                }
                Err(_) => break,
            }
        }
        None
    }

    fn drain(&self, log: &mut Vec<String>) {
        while let Ok(l) = self.lines.try_recv() {
            log.push(l);
        }
    }
}

impl Drop for AppProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn fixture(exe: &Path, rect: (i32, i32, i32, i32), period: u32, static_after: i64) -> Child {
    let c = Command::new(exe)
        .args([rect.0, rect.1, rect.2, rect.3].map(|v| v.to_string()))
        .arg(period.to_string())
        .arg(static_after.to_string())
        .stdout(Stdio::null())
        .spawn()
        .expect("start fixture");
    std::thread::sleep(Duration::from_millis(700));
    c
}

fn gifs(dir: &Path) -> Vec<PathBuf> {
    // The advanced fixture keeps its settings alongside the recordings. A
    // .gif.part can also exist during a pause, before the GIF is published.
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read test output directory")
        .map(|e| e.expect("read test output entry").path())
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
                && p.is_file()
        })
        .collect();
    v.sort();
    v
}

fn working_set_kb(pid: u32) -> Option<u64> {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let field = text.split("\",\"").nth(4)?;
    field
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()
}

/// Center a physical fixture, leaving space on every side for the drag and the cursor.
fn centered(m: MonitorGeometry, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (mw, mh) = (m.size.0 as i32, m.size.1 as i32);
    let (w, h) = (w.min(mw - 48), h.min(mh - 48));
    (m.origin.0 + (mw - w) / 2, m.origin.1 + (mh - h) / 2, w, h)
}

fn park_cursor(m: MonitorGeometry) {
    move_to(m.origin.0 + 12, m.origin.1 + 12);
}

/// Use the real monitor handles. A failed enumeration is not a single-monitor setup.
fn displays() -> Result<Vec<MonitorGeometry>, String> {
    let primary = Monitor::primary().map_err(|e| e.to_string())?;
    let mut all = Monitor::enumerate().map_err(|e| e.to_string())?;
    let index = all
        .iter()
        .position(|m| *m == primary)
        .ok_or("primary monitor missing")?;
    all.swap(0, index);
    all.into_iter()
        .map(|m| {
            grif::capture::monitor_geometry(m.as_raw_hmonitor() as isize)
                .ok_or_else(|| "monitor disconnected during enumeration".into())
        })
        .collect()
}

fn result_path(result: &str) -> Option<&Path> {
    let (path, _) = result.strip_prefix("RESULT ")?.rsplit_once(" frames=")?;
    Some(Path::new(path))
}

/// PIDs of every running `grif.exe`, whichever copy (installed or built).
fn running_grifs() -> Vec<u32> {
    let Ok(out) = Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq grif.exe", "/FO", "CSV", "/NH"])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("\"grif.exe\""))
        .filter_map(|l| l.split("\",\"").nth(1)?.parse().ok())
        .collect()
}

// ---------- report ----------

struct Report {
    lines: Vec<String>,
    failures: u32,
}

impl Report {
    fn check(&mut self, ok: bool, what: String) {
        self.lines
            .push(format!("- {} {what}", if ok { "✅" } else { "❌" }));
        if !ok {
            self.failures += 1;
        }
        println!("{} {what}", if ok { "OK  " } else { "FAIL" });
    }
    fn title(&mut self, t: &str) {
        self.lines.push(format!("\n## {t}\n"));
        println!("\n== {t}");
    }
    fn note(&mut self, t: String) {
        self.lines.push(t.clone());
        println!("   {t}");
    }
}

fn describe(i: &GifInfo) -> String {
    let segs: Vec<String> = i
        .segments
        .iter()
        .map(|(c, d)| format!("{} {:.2}s", COLOR_NAMES[*c], f64::from(*d) / 100.0))
        .collect();
    format!(
        "GIF {}×{}, {} frames, {:.2} s, pixels outside the fixture palette: {:.3}%. Segments: {}",
        i.w,
        i.h,
        i.frames,
        f64::from(i.cs) / 100.0,
        i.foreign_pct,
        segs.join(" → ")
    )
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let primary_only = std::env::args().any(|a| a == "--primary-only");
    let out = root
        .join("proof")
        .join(if primary_only { "e2e-primary" } else { "e2e" });
    let _ = fs::remove_dir_all(&out);
    let gif_dir = out.join("gifs");
    fs::create_dir_all(&gif_dir).unwrap();
    let config = out.join("config.json");
    // A near-full-height selection forces Stop inside the recorded area even on 4K displays.
    grif::settings::Settings {
        output_dir: gif_dir.clone(),
        max_height: 4320,
        check_for_updates: false,
        ..Default::default()
    }
    .save(&config)
    .unwrap();
    let release = std::env::args().any(|a| a == "--release");
    let bin = root.join("target").join("debug");
    // `--release` tests the distribution binary (no console); the fixture remains the debug build.
    let app_exe = root
        .join("target")
        .join(if release { "release" } else { "debug" })
        .join("grif.exe");
    let fixture_exe = bin.join("examples").join("fixture.exe");
    let mut log = Vec::new();
    println!("binary under test: {}", app_exe.display());
    let mut r = Report {
        lines: vec![
            "# End-to-end test — Grif\n".into(),
            "Executed by `examples/e2e.rs` on real Windows: the app is driven by synthetic keyboard and mouse input (`SendInput`) over a fixture window painting known colors (changing every 0.5 s). GIFs are decoded and checked pixel by pixel.".into(),
            // `scripts/bump-version.ps1` reads this line to tell a release-build run.
            format!(
                "\nBuild under test: **{}** (`{}`)",
                if release { "release" } else { "debug" },
                app_exe.display()
            ),
        ],
        failures: 0,
    };
    // Grif is single-instance: a copy already running (the installed one in the tray, say) makes
    // the copy under test exit silently, and every check would fail for that reason alone.
    // Stop before sending any input.
    let others = running_grifs();
    if !others.is_empty() {
        let why = format!(
            "another Grif is already running (PID {others:?}); the copy under test would exit \
             at once. Quit it (tray → Quit, or `grif.exe grif://quit`) and run the test again."
        );
        r.lines.push(format!("\n**Not run: {why}**"));
        fs::write(out.join("REPORT.md"), r.lines.join("\n")).unwrap();
        eprintln!("NOT RUN: {why}");
        std::process::exit(2);
    }
    let monitors = displays().unwrap_or_else(|why| {
        r.note(format!("**Not run: {why}**"));
        fs::write(out.join("REPORT.md"), r.lines.join("\n")).unwrap();
        std::process::exit(2);
    });
    let primary = monitors[0];
    r.note(format!("Displays (primary first): {monitors:?}"));
    let tested = if primary_only {
        &monitors[..1]
    } else {
        &monitors[..]
    };
    for m in tested {
        if m.size.0 < 640
            || !(480..=4368).contains(&m.size.1)
            || f64::from(m.size.0 - 48) / m.scale < f64::from(grif::ui::indicator::PILL.0)
        {
            r.note(format!(
                "**Not run: display cannot fit the Stop test: {m:?}**"
            ));
            fs::write(out.join("REPORT.md"), r.lines.join("\n")).unwrap();
            std::process::exit(2);
        }
    }
    let mut original = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut original);
    }

    let app = AppProc::start(&app_exe, &config, &[]);
    let ready = app.wait_for("READY", Duration::from_secs(20), &mut log);
    r.title("0. Initialization");
    r.check(
        ready.is_some(),
        format!(
            "app started and registered the global shortcut (`{}`)",
            ready.unwrap_or_default()
        ),
    );

    if r.failures != 0 {
        drop(app);
        fs::write(out.join("REPORT.md"), r.lines.join("\n")).unwrap();
        std::process::exit(1);
    }

    // ---------- 1. complete shortcut flow ----------
    r.title("1. Shortcut → selection → recording → shortcut → GIF");
    let rect = centered(primary, 480, 320);
    let mut fx = fixture(&fixture_exe, rect, 500, 5000);
    // The selector opens on the cursor's monitor: ensure it is the primary monitor.
    move_to(rect.0 - 20, rect.1 - 20);
    std::thread::sleep(Duration::from_millis(200));
    hotkey();
    std::thread::sleep(Duration::from_millis(900));
    screenshot(
        &out.join("1-selector-open.png"),
        rect.0 - 20,
        rect.1 - 20,
        rect.2 + 40,
        rect.3 + 40,
    );
    drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
    let released = Instant::now();
    park_cursor(primary); // cursor outside the recorded area
    std::thread::sleep(Duration::from_millis(1500));
    screenshot(
        &out.join("1-recording.png"),
        rect.0 - 20,
        rect.1 - 20,
        rect.2 + 40,
        rect.3 + 40,
    );
    std::thread::sleep(Duration::from_millis(4500));
    hotkey();
    let elapsed = released.elapsed().as_secs_f64();
    let res = app.wait_for("RESULT", Duration::from_secs(20), &mut log);
    std::thread::sleep(Duration::from_millis(600));
    let mut bounds = RECT::default();
    if let Ok(hwnd) = unsafe { FindWindowW(None, windows::core::w!("Grif")) }
        && unsafe { GetWindowRect(hwnd, &mut bounds) }.is_ok()
    {
        screenshot(
            &out.join("1-result.png"),
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
        );
    }
    let _ = fx.kill();
    r.check(
        res.is_some(),
        format!("GIF published: `{}`", res.clone().unwrap_or_default()),
    );
    if let Some(path) = gifs(&gif_dir).first() {
        let i = inspect(path, Some(&out.join("1-frames")));
        r.note(describe(&i));
        r.check(
            (i.w, i.h) == (480, 320),
            format!("dimensions = dragged selection (480×320): {}×{}", i.w, i.h),
        );
        r.check(
            i.foreign_pct < 0.5,
            format!(
                "no selector/mask/indicator/cursor in GIF ({:.3}% unexpected pixels)",
                i.foreign_pct
            ),
        );
        let real = elapsed;
        let gifd = f64::from(i.cs) / 100.0;
        r.check((real - gifd) >= -0.05 && (real - gifd) < 0.8, format!("GIF duration ({gifd:.2}s) matches elapsed time between mouse release and shortcut ({real:.2}s), excluding startup"));
        let middle: Vec<u32> = i
            .segments
            .iter()
            .skip(1)
            .take(i.segments.len().saturating_sub(2))
            .map(|s| s.1)
            .collect();
        r.check(
            !middle.is_empty() && middle.iter().all(|&d| (40..=60).contains(&d)),
            format!("each intermediate color lasts 0.5 s ±0.1 (cs: {middle:?})"),
        );
        let last = i.segments.last().map(|s| s.1).unwrap_or(0);
        r.check(
            last >= 100,
            format!(
                "final static segment (fixture frozen) preserved: {:.2}s",
                f64::from(last) / 100.0
            ),
        );
    } else {
        r.check(false, "no GIF found".into());
    }
    hotkey(); // reopen the selector and close the result
    std::thread::sleep(Duration::from_millis(700));
    esc();
    std::thread::sleep(Duration::from_millis(500));

    // ---------- 2. Esc cancels ----------
    r.title("2. Esc cancels selection");
    let before = gifs(&gif_dir).len();
    hotkey();
    std::thread::sleep(Duration::from_millis(900));
    let (x, y, w, h) = centered(primary, 600, 200);
    screenshot(&out.join("2-selector-before-esc.png"), x, y, w, h);
    esc();
    std::thread::sleep(Duration::from_millis(900));
    screenshot(&out.join("2-after-esc.png"), x, y, w, h);
    app.drain(&mut log);
    r.check(
        gifs(&gif_dir).len() == before,
        "no GIF created after Esc".into(),
    );
    r.check(
        !log.iter().any(|l| l.starts_with("ERROR")),
        "no error reported".into(),
    );

    // ---------- 2b. Esc during recording ----------
    r.title("2b. Esc during recording discards without a GIF");
    let before = gifs(&gif_dir).len();
    app.drain(&mut log);
    let mark = log.len();
    let rect = centered(primary, 400, 260);
    let mut fx = fixture(&fixture_exe, rect, 500, i64::MAX);
    move_to(rect.0 - 20, rect.1 - 20);
    std::thread::sleep(Duration::from_millis(200));
    hotkey();
    std::thread::sleep(Duration::from_millis(900));
    drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
    park_cursor(primary);
    std::thread::sleep(Duration::from_millis(1500));
    let recording = indicator_window().is_some_and(|w| w.visible);
    esc();
    let cancelled = app.wait_for("CANCELLED", Duration::from_secs(10), &mut log);
    std::thread::sleep(Duration::from_millis(1500));
    app.drain(&mut log);
    let _ = fx.kill();
    r.check(
        recording,
        "recording in progress (indicator visible) before Esc".into(),
    );
    r.check(
        cancelled.is_some(),
        format!(
            "Esc cancelled recording: `{}`",
            cancelled.unwrap_or_default()
        ),
    );
    r.check(
        !indicator_window().is_some_and(|w| w.visible),
        "indicator and outline disappeared".into(),
    );
    r.check(
        gifs(&gif_dir).len() == before && !log[mark..].iter().any(|l| l.starts_with("RESULT")),
        "no GIF generated".into(),
    );
    let parts = fs::read_dir(&gif_dir)
        .map(|d| {
            d.filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
                .count()
        })
        .unwrap_or(0);
    r.check(
        parts == 0,
        format!("temporary files removed ({parts} `.part`)"),
    );

    // ---------- 3. Stop, click-through and capture exclusion on each display ----------
    for (index, &monitor) in tested.iter().enumerate() {
        let before = r.failures;
        let role = if index == 0 { "primary" } else { "secondary" };
        r.title(&format!(
            "3.{index} Stop and capture exclusion on {role} display {monitor:?}"
        ));
        // 24 physical pixels above and below leave no room for the 40 pt control.
        let px = |pt: f64| (pt * monitor.scale).round() as i32;
        let rect = centered(monitor, px(300.0).max(500), monitor.size.1 as i32 - 48);
        let mut fx = fixture(&fixture_exe, rect, 500, i64::MAX);
        move_to(rect.0 + 10, rect.1 + 10);
        std::thread::sleep(Duration::from_millis(200));
        hotkey();
        std::thread::sleep(Duration::from_millis(900));
        drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
        park_cursor(monitor);
        std::thread::sleep(Duration::from_millis(2500));
        screenshot(
            &out.join(format!("3-{index}-recording-indicator-over-area.png")),
            rect.0 - 12,
            rect.1 - 12,
            rect.2 + 24,
            px(80.0),
        );
        let ind = indicator_window();
        r.note(format!("Native indicator window during recording: {ind:?}"));
        r.check(
            ind.as_ref().is_some_and(|w| {
                w.visible
                    && w.affinity == 0x11
                    && w.rect.0 <= rect.0 - 2
                    && w.rect.1 <= rect.1 - 2
                    && w.rect.2 >= rect.0 + rect.2 + 2
                    && w.rect.3 >= rect.1 + rect.3 + 2
            }),
            "indicator visible, with WDA_EXCLUDEFROMCAPTURE (0x11), covering the entire area plus a 2 px outline".into(),
        );
        // Mouse in the middle of the area: the overlay lets the click pass to the app beneath.
        move_to(rect.0 + rect.2 / 2, rect.1 + rect.3 / 2);
        std::thread::sleep(Duration::from_millis(400));
        let middle = indicator_window();
        // Pill (270×40) in the selection's top-right corner, 8 pt below the top; button on the right.
        let (bx, by) = (rect.0 + rect.2 - px(45.0), rect.1 + px(28.0));
        move_to(bx, by);
        std::thread::sleep(Duration::from_millis(400));
        let on_button = indicator_window();
        r.note(format!(
            "click-through in the middle of the area: {:?}; over Stop: {:?}",
            middle.as_ref().map(|w| w.click_through),
            on_button.as_ref().map(|w| w.click_through)
        ));
        r.check(
            middle.is_some_and(|w| w.click_through) && on_button.is_some_and(|w| !w.click_through),
            "outline passes clicks through while the Stop button accepts them".into(),
        );
        if r.failures != before {
            // Never click through a missing or misplaced Stop button into another app.
            esc();
            let _ = fx.kill();
            let _ = fx.wait();
            break;
        }
        click(bx, by);
        let res = app.wait_for("RESULT", Duration::from_secs(20), &mut log);
        let _ = fx.kill();
        let _ = fx.wait();
        r.check(
            res.is_some(),
            format!(
                "clicking Stop finished recording: `{}`",
                res.clone().unwrap_or_default()
            ),
        );
        if let Some(path) = res.as_deref().and_then(result_path) {
            let i = inspect(path, Some(&out.join(format!("3-{index}-frames"))));
            r.note(describe(&i));
            r.check(
                (i32::from(i.w), i32::from(i.h)) == (rect.2, rect.3),
                format!(
                    "expected {}×{} on {role} display: {}×{}",
                    rect.2, rect.3, i.w, i.h
                ),
            );
            r.check(
                i.foreign_pct < 0.5,
                format!(
                    "indicator over the area does NOT appear in the GIF ({:.3}% unexpected pixels)",
                    i.foreign_pct
                ),
            );
        } else {
            r.check(false, "missing result path for Stop".into());
        }
        let indicator = log
            .iter()
            .rev()
            .find(|l| l.starts_with("INDICATOR"))
            .cloned();
        r.note(format!(
            "Rune's exclusion report: `{}`",
            indicator.unwrap_or_else(|| "not reported".into())
        ));
        hotkey();
        std::thread::sleep(Duration::from_millis(700));
        esc();
        std::thread::sleep(Duration::from_millis(500));
    }

    if tested.len() == 1 {
        let why = if monitors.len() == 1 {
            "not connected"
        } else {
            "--primary-only"
        };
        r.note(format!("SKIP: secondary display ({why})"));
    }

    // ---------- 4. static screen ----------
    r.title("4. Stop with a completely static screen");
    let rect = centered(primary, 300, 200);
    let mut fx = fixture(&fixture_exe, rect, 500, 0);
    move_to(rect.0 + 10, rect.1 + 10); // selector opens on the cursor's monitor
    std::thread::sleep(Duration::from_millis(200));
    hotkey();
    std::thread::sleep(Duration::from_millis(900));
    drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
    let released = Instant::now();
    park_cursor(primary);
    std::thread::sleep(Duration::from_millis(3000));
    hotkey();
    let real = released.elapsed().as_secs_f64();
    let res = app.wait_for("RESULT", Duration::from_secs(20), &mut log);
    let _ = fx.kill();
    if let Some(path) = res.as_deref().and_then(result_path) {
        let i = inspect(path, None);
        r.note(describe(&i));
        let gifd = f64::from(i.cs) / 100.0;
        r.check(i.segments.len() == 1 && (real - gifd) >= -0.05 && (real - gifd) < 0.8, format!("one image lasting {gifd:.2}s (actual {real:.2}s): stopping did not depend on a new frame"));
    } else {
        r.check(
            false,
            "stopping on a static screen did not produce a GIF".into(),
        );
    }
    hotkey();
    std::thread::sleep(Duration::from_millis(700));
    esc();
    std::thread::sleep(Duration::from_millis(500));

    // ---------- 5. repeated sessions and memory ----------
    r.title("5. Five consecutive sessions (stability and memory)");
    let pid = app.child.id();
    let rect = centered(primary, 640, 480);
    let mut fx = fixture(&fixture_exe, rect, 200, i64::MAX);
    let mut mem = Vec::new();
    let mut ok = 0;
    for _ in 0..5 {
        hotkey();
        std::thread::sleep(Duration::from_millis(800));
        drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
        park_cursor(primary);
        std::thread::sleep(Duration::from_millis(2000));
        hotkey();
        if app
            .wait_for("RESULT", Duration::from_secs(20), &mut log)
            .is_some()
        {
            ok += 1;
        }
        std::thread::sleep(Duration::from_millis(400));
        mem.push(working_set_kb(pid).unwrap_or(0) / 1024);
    }
    let _ = fx.kill();
    r.check(ok == 5, format!("5 of 5 sessions produced GIFs ({ok})"));
    r.note(format!(
        "Memory (working set, MiB) after each session: {mem:?}"
    ));
    let growth = mem.last().copied().unwrap_or(0) as i64 - mem.get(1).copied().unwrap_or(0) as i64;
    r.check(
        growth < 60,
        format!(
            "no substantial persistent growth between the 2nd and 5th sessions ({growth:+} MiB)"
        ),
    );

    app.drain(&mut log);
    let temps = fs::read_dir(&gif_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
        .count();
    r.title("6. Files");
    r.check(
        temps == 0,
        format!("no `.part` temporary files left ({temps})"),
    );
    let names: Vec<String> = gifs(&gif_dir)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into())
        .collect();
    let unique: std::collections::HashSet<_> = names.iter().collect();
    r.check(
        unique.len() == names.len() && names.len() == 7 + tested.len(),
        format!("{} GIFs with unique names: {names:?}", names.len()),
    );
    r.check(
        !log.iter().any(|l| l.starts_with("ERROR")),
        "no error reported by the app".into(),
    );

    drop(app);

    // ---------- 7. settings through the UI ----------
    r.title("7. Settings: FPS and changing the shortcut through the UI");
    let app = AppProc::start(&app_exe, &config, &["--settings"]);
    let ready = app.wait_for("READY", Duration::from_secs(20), &mut log);
    r.check(
        ready.is_some(),
        "app restarted with the settings window".into(),
    );
    std::thread::sleep(Duration::from_millis(1200));
    match ready.and_then(|_| settings_window()) {
        None => r.check(false, "settings window not found".into()),
        Some((ox, oy, scale)) => {
            let pos = settings_positions();
            let at = |k: &str| {
                let (x, y) = pos.iter().find(|p| p.0 == k).map(|p| (p.1, p.2)).unwrap();
                (
                    ox + (f64::from(x) * scale) as i32,
                    oy + (f64::from(y) * scale) as i32,
                )
            };
            let w = (f64::from(grif::ui::settings_ui::SIZE.0) * scale) as i32;
            let h = (f64::from(grif::ui::settings_ui::SIZE.1) * scale) as i32;
            screenshot(&out.join("7-settings.png"), ox, oy, w, h);
            let (x, y) = at("fps/segment3");
            click(x, y);
            std::thread::sleep(Duration::from_millis(600));
            let saved = fs::read_to_string(&config).unwrap_or_default();
            r.check(
                saved.contains("\"fps\": 30"),
                "clicking 30 fps saved `\"fps\": 30` in config.json".into(),
            );
            let (x, y) = at("shortcut");
            click(x, y);
            std::thread::sleep(Duration::from_millis(400));
            chord(&[VK_CONTROL, VK_SHIFT], VK_F9);
            std::thread::sleep(Duration::from_millis(700));
            screenshot(&out.join("7-new-shortcut.png"), ox, oy, w, h);
            let saved = fs::read_to_string(&config).unwrap_or_default();
            r.check(
                saved.contains("\"shortcut\": \"ctrl+shift+f9\""),
                "recording Ctrl+Shift+F9 saved the new shortcut".into(),
            );
            app.drain(&mut log);
            let count = |log: &Vec<String>| {
                log.iter()
                    .filter(|l| l.starts_with("TRACE event Hotkey"))
                    .count()
            };
            let before = count(&log);
            hotkey(); // old shortcut: should do nothing
            std::thread::sleep(Duration::from_millis(700));
            app.drain(&mut log);
            r.check(
                count(&log) == before,
                "the old shortcut (Ctrl+Alt+G) was released".into(),
            );
            park_cursor(primary);
            chord(&[VK_CONTROL, VK_SHIFT], VK_F9);
            std::thread::sleep(Duration::from_millis(900));
            app.drain(&mut log);
            r.check(
                count(&log) == before + 1,
                "the new shortcut (Ctrl+Shift+F9) opens the selector".into(),
            );
            esc();
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    drop(app);
    if r.failures == 0
        && let Err(error) = advanced::run(&app_exe, &fixture_exe, &out, primary, &mut log, &mut r)
    {
        r.check(false, error);
    }
    unsafe {
        let _ = SetCursorPos(original.x, original.y);
    }
    r.lines.push(format!(
        "\n## App log (stdout/stderr)\n\n```text\n{}\n```",
        log.join("\n")
    ));
    r.lines
        .push(format!("\n**Result: {} failure(s).**", r.failures));
    fs::write(out.join("REPORT.md"), r.lines.join("\n")).unwrap();
    println!(
        "\n{} failure(s). Report: {}",
        r.failures,
        out.join("REPORT.md").display()
    );
    std::process::exit(if r.failures == 0 { 0 } else { 1 });
}
