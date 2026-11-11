//! Prova ponta a ponta no Windows real: dirige o `recorte-gif.exe` como um usuário,
//! com teclado e mouse sintéticos (`SendInput`), sobre uma janela-fixture de cores conhecidas,
//! e verifica os GIFs produzidos.
//!
//! `cargo build --examples && cargo build && target/debug/examples/e2e.exe`
//!
//! Move o mouse e pressiona `ctrl+alt+g`/Esc: não use o computador enquanto roda (~40 s).
//! Resultados em `proof/e2e/` (GIFs, capturas de tela e `RELATORIO.md`).

use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

const PALETA: [[u8; 3]; 6] = [
    [230, 30, 30],
    [30, 200, 60],
    [30, 80, 230],
    [240, 220, 20],
    [200, 40, 220],
    [20, 210, 220],
];
const NOMES: [&str; 6] = ["vermelho", "verde", "azul", "amarelo", "magenta", "ciano"];

// ---------- entrada sintética ----------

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
    // Um movimento relativo nulo gera WM_MOUSEMOVE para a janela sob o cursor.
    mouse(MOUSEEVENTF_MOVE);
}

fn drag(from: (i32, i32), to: (i32, i32)) {
    move_to(from.0, from.1);
    std::thread::sleep(Duration::from_millis(120));
    mouse(MOUSEEVENTF_LEFTDOWN);
    std::thread::sleep(Duration::from_millis(60));
    let steps = 20;
    for i in 1..=steps {
        let x = from.0 + (to.0 - from.0) * i / steps;
        let y = from.1 + (to.1 - from.1) * i / steps;
        move_to(x, y);
        std::thread::sleep(Duration::from_millis(15));
    }
    std::thread::sleep(Duration::from_millis(60));
    mouse(MOUSEEVENTF_LEFTUP);
}

fn click(x: i32, y: i32) {
    move_to(x, y);
    std::thread::sleep(Duration::from_millis(150));
    mouse(MOUSEEVENTF_LEFTDOWN);
    std::thread::sleep(Duration::from_millis(50));
    mouse(MOUSEEVENTF_LEFTUP);
}

// ---------- captura de tela para o relatório (GDI) ----------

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

// ---------- janela nativa do indicador ----------

#[derive(Debug)]
#[allow(dead_code)]
struct NativeWindow {
    visible: bool,
    rect: (i32, i32, i32, i32),
    affinity: u32,
    /// WS_EX_TRANSPARENT: o Rune liga quando o mouse está fora das regiões clicáveis.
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
        let hwnd: HWND = FindWindowW(None, &HSTRING::from("Recorte GIF — gravando")).ok()?;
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

/// Origem da área cliente da janela de configurações (pixels físicos) e escala.
fn settings_window() -> Option<(i32, i32, f64)> {
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::HSTRING;
    unsafe {
        let hwnd = FindWindowW(None, &HSTRING::from("Recorte GIF — Configurações")).ok()?;
        let mut p = POINT::default();
        let _ = ClientToScreen(hwnd, &mut p);
        Some((p.x, p.y, f64::from(GetDpiForWindow(hwnd)) / 96.0))
    }
}

/// Posições (pontos lógicos) dos controles, calculadas pelo runtime headless do Rune
/// com a mesma view usada pelo app.
fn settings_positions() -> Vec<(String, f32, f32)> {
    use recorte_gif::ui::settings_ui::{SIZE, SettingsUi, view};
    let ui = SettingsUi::new(
        recorte_gif::settings::Settings::default(),
        std::rc::Rc::new(|_: Option<&rune::Shortcut>| Ok(())),
        std::sync::Arc::new(|_| {}),
    );
    let env = rune::Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = rune::Runtime::new(ui, view, SIZE, env);
    rt.frame(0.0);
    ["fps/segment3", "atalho"]
        .iter()
        .map(|k| {
            let (x, y) = rt.find(k).unwrap();
            (k.to_string(), x, y)
        })
        .collect()
}

// ---------- verificação do GIF ----------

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
    PALETA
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

// ---------- processos ----------

struct AppProc {
    child: Child,
    lines: Receiver<String>,
}

impl AppProc {
    fn start(exe: &Path, config: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(exe)
            .args(args)
            .env("RECORTE_GIF_CONFIG", config)
            .env("RECORTE_GIF_TRACE", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("iniciar recorte-gif");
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

    /// Espera uma linha que começa com `prefix`; guarda as outras no log.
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
        .expect("iniciar fixture");
    std::thread::sleep(Duration::from_millis(700));
    c
}

fn gifs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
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

// ---------- relatório ----------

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
        println!("{} {what}", if ok { "OK  " } else { "FALHA" });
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
        .map(|(c, d)| format!("{} {:.2}s", NOMES[*c], f64::from(*d) / 100.0))
        .collect();
    format!(
        "GIF {}×{}, {} frames, {:.2} s, pixels fora da paleta da fixture: {:.3}%. Trechos: {}",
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
    let out = root.join("proof").join("e2e");
    let _ = fs::remove_dir_all(&out);
    let gif_dir = out.join("gifs");
    fs::create_dir_all(&gif_dir).unwrap();
    let config = out.join("config.json");
    fs::write(
        &config,
        format!(
            "{{\"atalho\":\"ctrl+alt+g\",\"fps\":15,\"cursor\":true,\"pasta\":{:?},\"duracao_max_s\":60}}",
            gif_dir.display().to_string()
        ),
    )
    .unwrap();
    let release = std::env::args().any(|a| a == "--release");
    let bin = root.join("target").join("debug");
    // `--release` testa o binário de distribuição (sem console); a fixture continua a de debug.
    let app_exe = root
        .join("target")
        .join(if release { "release" } else { "debug" })
        .join("recorte-gif.exe");
    let fixture_exe = bin.join("examples").join("fixture.exe");
    let mut log = Vec::new();
    println!("binário testado: {}", app_exe.display());
    let mut r = Report {
        lines: vec![
            "# Prova ponta a ponta — Recorte GIF\n".into(),
            "Executado por `examples/e2e.rs` no Windows real: o app é dirigido por teclado e mouse sintéticos (`SendInput`) sobre uma janela-fixture que pinta cores conhecidas (troca a cada 0,5 s). Os GIFs são decodificados e conferidos pixel a pixel.".into(),
        ],
        failures: 0,
    };
    let mut original = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut original);
    }

    let app = AppProc::start(&app_exe, &config, &[]);
    let ready = app.wait_for("PRONTO", Duration::from_secs(20), &mut log);
    r.title("0. Inicialização");
    r.check(
        ready.is_some(),
        format!(
            "app iniciou e registrou o atalho global (`{}`)",
            ready.unwrap_or_default()
        ),
    );

    // ---------- 1. fluxo completo com o atalho ----------
    r.title("1. Atalho → seleção → gravação → atalho → GIF");
    let rect = (300, 200, 480, 320);
    let mut fx = fixture(&fixture_exe, rect, 500, 5000);
    // O seletor abre no monitor do cursor: garante o monitor principal.
    move_to(rect.0 - 20, rect.1 - 20);
    std::thread::sleep(Duration::from_millis(200));
    hotkey();
    std::thread::sleep(Duration::from_millis(900));
    screenshot(&out.join("1-seletor-aberto.png"), 250, 150, 900, 450);
    drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
    let released = Instant::now();
    move_to(1900, 1060); // cursor fora da área gravada
    std::thread::sleep(Duration::from_millis(1500));
    screenshot(&out.join("1-gravando.png"), 250, 150, 600, 450);
    std::thread::sleep(Duration::from_millis(4500));
    hotkey();
    let elapsed = released.elapsed().as_secs_f64();
    let res = app.wait_for("RESULTADO", Duration::from_secs(20), &mut log);
    std::thread::sleep(Duration::from_millis(600));
    screenshot(&out.join("1-resultado.png"), 1380, 560, 540, 520);
    let _ = fx.kill();
    r.check(
        res.is_some(),
        format!("GIF publicado: `{}`", res.clone().unwrap_or_default()),
    );
    if let Some(path) = gifs(&gif_dir).first() {
        let i = inspect(path, Some(&out.join("1-frames")));
        r.note(describe(&i));
        r.check(
            (i.w, i.h) == (480, 320),
            format!("dimensões = seleção arrastada (480×320): {}×{}", i.w, i.h),
        );
        r.check(
            i.foreign_pct < 0.5,
            format!(
                "nenhum seletor/máscara/indicador/cursor no GIF ({:.3}% pixels estranhos)",
                i.foreign_pct
            ),
        );
        let real = elapsed;
        let gifd = f64::from(i.cs) / 100.0;
        r.check((real - gifd) >= -0.05 && (real - gifd) < 0.8, format!("duração do GIF ({gifd:.2}s) corresponde ao tempo real entre soltar o mouse e apertar o atalho ({real:.2}s), descontada a inicialização"));
        let middle: Vec<u32> = i
            .segments
            .iter()
            .skip(1)
            .take(i.segments.len().saturating_sub(2))
            .map(|s| s.1)
            .collect();
        r.check(
            !middle.is_empty() && middle.iter().all(|&d| (40..=60).contains(&d)),
            format!("cada cor intermediária dura 0,5 s ±0,1 (cs: {middle:?})"),
        );
        let last = i.segments.last().map(|s| s.1).unwrap_or(0);
        r.check(
            last >= 100,
            format!(
                "trecho final estático (fixture parada) preservado: {:.2}s",
                f64::from(last) / 100.0
            ),
        );
    } else {
        r.check(false, "nenhum GIF encontrado".into());
    }
    hotkey(); // reabre seletor e fecha o resultado
    std::thread::sleep(Duration::from_millis(700));
    esc();
    std::thread::sleep(Duration::from_millis(500));

    // ---------- 2. Esc cancela ----------
    r.title("2. Esc cancela a seleção");
    let before = gifs(&gif_dir).len();
    hotkey();
    std::thread::sleep(Duration::from_millis(900));
    screenshot(&out.join("2-seletor-antes-do-esc.png"), 660, 440, 600, 200);
    esc();
    std::thread::sleep(Duration::from_millis(900));
    screenshot(&out.join("2-depois-do-esc.png"), 660, 440, 600, 200);
    app.drain(&mut log);
    r.check(
        gifs(&gif_dir).len() == before,
        "nenhum GIF criado após Esc".into(),
    );
    r.check(
        !log.iter().any(|l| l.starts_with("ERRO")),
        "nenhum erro reportado".into(),
    );

    // ---------- 2b. Esc durante a gravação ----------
    r.title("2b. Esc durante a gravação descarta sem GIF");
    let before = gifs(&gif_dir).len();
    app.drain(&mut log);
    let mark = log.len();
    let rect = (300, 200, 400, 260);
    let mut fx = fixture(&fixture_exe, rect, 500, i64::MAX);
    move_to(rect.0 - 20, rect.1 - 20);
    std::thread::sleep(Duration::from_millis(200));
    hotkey();
    std::thread::sleep(Duration::from_millis(900));
    drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
    move_to(1900, 1060);
    std::thread::sleep(Duration::from_millis(1500));
    let recording = indicator_window().is_some_and(|w| w.visible);
    esc();
    let cancelled = app.wait_for("CANCELADO", Duration::from_secs(10), &mut log);
    std::thread::sleep(Duration::from_millis(1500));
    app.drain(&mut log);
    let _ = fx.kill();
    r.check(
        recording,
        "gravação em andamento (indicador visível) antes do Esc".into(),
    );
    r.check(
        cancelled.is_some(),
        format!(
            "Esc cancelou a gravação: `{}`",
            cancelled.unwrap_or_default()
        ),
    );
    r.check(
        !indicator_window().is_some_and(|w| w.visible),
        "indicador e moldura sumiram".into(),
    );
    r.check(
        gifs(&gif_dir).len() == before && !log[mark..].iter().any(|l| l.starts_with("RESULTADO")),
        "nenhum GIF gerado".into(),
    );
    let parts = fs::read_dir(&gif_dir)
        .map(|d| {
            d.filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
                .count()
        })
        .unwrap_or(0);
    r.check(parts == 0, format!("temporário removido ({parts} `.part`)"));

    // ---------- 3. botão Parar, indicador sobre a área, segundo monitor ----------
    r.title(
        "3. Botão Parar do indicador, com o indicador dentro da área gravada (exclusão da captura)",
    );
    let rect = (2300, 40, 500, 1000); // segundo monitor; sem espaço acima/abaixo
    let mut fx = fixture(&fixture_exe, rect, 500, i64::MAX);
    move_to(rect.0 + 10, rect.1 + 10);
    std::thread::sleep(Duration::from_millis(200));
    hotkey();
    std::thread::sleep(Duration::from_millis(900));
    drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
    move_to(3800, 1060);
    std::thread::sleep(Duration::from_millis(2500));
    screenshot(
        &out.join("3-gravando-indicador-sobre-a-area.png"),
        2280,
        20,
        540,
        200,
    );
    let ind = indicator_window();
    r.note(format!(
        "Janela nativa do indicador durante a gravação: {ind:?}"
    ));
    r.check(
        ind.as_ref().is_some_and(|w| {
            w.visible
                && w.affinity == 0x11
                && w.rect.0 <= rect.0 - 2
                && w.rect.1 <= rect.1 - 2
                && w.rect.2 >= rect.0 + rect.2 + 2
                && w.rect.3 >= rect.1 + rect.3 + 2
        }),
        "indicador visível, com WDA_EXCLUDEFROMCAPTURE (0x11), cobrindo a área inteira + moldura de 2 px".into(),
    );
    // Mouse no meio da área: o overlay deixa o clique passar para o app embaixo.
    move_to(rect.0 + rect.2 / 2, rect.1 + rect.3 / 2);
    std::thread::sleep(Duration::from_millis(400));
    let middle = indicator_window();
    // Pílula (270×40) no canto superior direito da seleção, 8 pt abaixo do topo; botão à direita.
    let (bx, by) = (rect.0 + rect.2 - 10 - 35, rect.1 + 8 + 20);
    move_to(bx, by);
    std::thread::sleep(Duration::from_millis(400));
    let on_button = indicator_window();
    r.note(format!(
        "click-through no meio da área: {:?}; sobre o Parar: {:?}",
        middle.as_ref().map(|w| w.click_through),
        on_button.as_ref().map(|w| w.click_through)
    ));
    r.check(
        middle.is_some_and(|w| w.click_through) && on_button.is_some_and(|w| !w.click_through),
        "moldura não bloqueia o mouse dentro da área; só o botão Parar recebe clique".into(),
    );
    click(bx, by);
    let res = app.wait_for("RESULTADO", Duration::from_secs(20), &mut log);
    let _ = fx.kill();
    r.check(
        res.is_some(),
        format!(
            "clicar em Parar finalizou: `{}`",
            res.clone().unwrap_or_default()
        ),
    );
    if let Some(path) = res
        .as_ref()
        .and_then(|l| l.split(' ').nth(1))
        .map(PathBuf::from)
    {
        let i = inspect(&path, Some(&out.join("3-frames")));
        r.note(describe(&i));
        r.check(
            (i.w, i.h) == (500, 1000),
            format!("dimensões no segundo monitor (500×1000): {}×{}", i.w, i.h),
        );
        r.check(
            i.foreign_pct < 0.5,
            format!(
                "indicador sobre a área NÃO aparece no GIF ({:.3}% pixels estranhos)",
                i.foreign_pct
            ),
        );
    }
    let indicator = log.iter().find(|l| l.starts_with("INDICADOR")).cloned();
    r.note(format!(
        "Relato do Rune sobre a exclusão: `{}`",
        indicator.unwrap_or_else(|| "não informado".into())
    ));
    hotkey();
    std::thread::sleep(Duration::from_millis(700));
    esc();
    std::thread::sleep(Duration::from_millis(500));

    // ---------- 4. tela estática ----------
    r.title("4. Parar com a tela totalmente estática");
    let rect = (400, 300, 300, 200);
    let mut fx = fixture(&fixture_exe, rect, 500, 0);
    move_to(rect.0 + 10, rect.1 + 10); // o seletor abre no monitor do cursor
    std::thread::sleep(Duration::from_millis(200));
    hotkey();
    std::thread::sleep(Duration::from_millis(900));
    drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
    let released = Instant::now();
    move_to(1900, 1060);
    std::thread::sleep(Duration::from_millis(3000));
    hotkey();
    let real = released.elapsed().as_secs_f64();
    let res = app.wait_for("RESULTADO", Duration::from_secs(20), &mut log);
    let _ = fx.kill();
    if let Some(path) = res
        .as_ref()
        .and_then(|l| l.split(' ').nth(1))
        .map(PathBuf::from)
    {
        let i = inspect(&path, None);
        r.note(describe(&i));
        let gifd = f64::from(i.cs) / 100.0;
        r.check(i.segments.len() == 1 && (real - gifd) >= -0.05 && (real - gifd) < 0.8, format!("um único conteúdo durando {gifd:.2}s (real {real:.2}s): a parada não dependeu de frame novo"));
    } else {
        r.check(false, "parada em tela estática não gerou GIF".into());
    }
    hotkey();
    std::thread::sleep(Duration::from_millis(700));
    esc();
    std::thread::sleep(Duration::from_millis(500));

    // ---------- 5. sessões repetidas e memória ----------
    r.title("5. Cinco sessões seguidas (estabilidade e memória)");
    let pid = app.child.id();
    let rect = (300, 200, 640, 480);
    let mut fx = fixture(&fixture_exe, rect, 200, i64::MAX);
    let mut mem = Vec::new();
    let mut ok = 0;
    for _ in 0..5 {
        hotkey();
        std::thread::sleep(Duration::from_millis(800));
        drag((rect.0, rect.1), (rect.0 + rect.2, rect.1 + rect.3));
        move_to(1900, 1060);
        std::thread::sleep(Duration::from_millis(2000));
        hotkey();
        if app
            .wait_for("RESULTADO", Duration::from_secs(20), &mut log)
            .is_some()
        {
            ok += 1;
        }
        std::thread::sleep(Duration::from_millis(400));
        mem.push(working_set_kb(pid).unwrap_or(0) / 1024);
    }
    let _ = fx.kill();
    r.check(ok == 5, format!("5 de 5 sessões geraram GIF ({ok})"));
    r.note(format!(
        "Memória (working set, MiB) após cada sessão: {mem:?}"
    ));
    let growth = mem.last().copied().unwrap_or(0) as i64 - mem.get(1).copied().unwrap_or(0) as i64;
    r.check(
        growth < 60,
        format!("sem crescimento persistente relevante entre a 2ª e a 5ª sessão ({growth:+} MiB)"),
    );

    app.drain(&mut log);
    let temps = fs::read_dir(&gif_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
        .count();
    r.title("6. Arquivos");
    r.check(
        temps == 0,
        format!("nenhum temporário `.part` sobrando ({temps})"),
    );
    let names: Vec<String> = gifs(&gif_dir)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into())
        .collect();
    let unique: std::collections::HashSet<_> = names.iter().collect();
    r.check(
        unique.len() == names.len() && names.len() >= 7,
        format!("{} GIFs com nomes únicos: {names:?}", names.len()),
    );
    r.check(
        !log.iter().any(|l| l.starts_with("ERRO")),
        "nenhum erro reportado pelo app".into(),
    );

    drop(app);

    // ---------- 7. configurações pela interface ----------
    r.title("7. Configurações: FPS e troca do atalho pela interface");
    let app = AppProc::start(&app_exe, &config, &["--configuracoes"]);
    let ready = app.wait_for("PRONTO", Duration::from_secs(20), &mut log);
    r.check(
        ready.is_some(),
        "app reiniciou com a janela de configurações".into(),
    );
    std::thread::sleep(Duration::from_millis(1200));
    match settings_window() {
        None => r.check(false, "janela de configurações não encontrada".into()),
        Some((ox, oy, scale)) => {
            let pos = settings_positions();
            let at = |k: &str| {
                let (x, y) = pos.iter().find(|p| p.0 == k).map(|p| (p.1, p.2)).unwrap();
                (
                    ox + (f64::from(x) * scale) as i32,
                    oy + (f64::from(y) * scale) as i32,
                )
            };
            let w = (f64::from(recorte_gif::ui::settings_ui::SIZE.0) * scale) as i32;
            let h = (f64::from(recorte_gif::ui::settings_ui::SIZE.1) * scale) as i32;
            screenshot(&out.join("7-configuracoes.png"), ox, oy, w, h);
            let (x, y) = at("fps/segment3");
            click(x, y);
            std::thread::sleep(Duration::from_millis(600));
            let saved = fs::read_to_string(&config).unwrap_or_default();
            r.check(
                saved.contains("\"fps\": 30"),
                "clicar em 30 fps gravou `\"fps\": 30` no config.json".into(),
            );
            let (x, y) = at("atalho");
            click(x, y);
            std::thread::sleep(Duration::from_millis(400));
            chord(&[VK_CONTROL, VK_SHIFT], VK_F9);
            std::thread::sleep(Duration::from_millis(700));
            screenshot(&out.join("7-novo-atalho.png"), ox, oy, w, h);
            let saved = fs::read_to_string(&config).unwrap_or_default();
            r.check(
                saved.contains("\"atalho\": \"ctrl+shift+f9\""),
                "gravar Ctrl+Shift+F9 no recorder salvou o novo atalho".into(),
            );
            app.drain(&mut log);
            let count = |log: &Vec<String>| {
                log.iter()
                    .filter(|l| l.starts_with("TRACE evento Hotkey"))
                    .count()
            };
            let before = count(&log);
            hotkey(); // atalho antigo: não deve fazer nada
            std::thread::sleep(Duration::from_millis(700));
            app.drain(&mut log);
            r.check(
                count(&log) == before,
                "o atalho antigo (Ctrl+Alt+G) foi liberado".into(),
            );
            move_to(960, 540);
            chord(&[VK_CONTROL, VK_SHIFT], VK_F9);
            std::thread::sleep(Duration::from_millis(900));
            app.drain(&mut log);
            r.check(
                count(&log) == before + 1,
                "o novo atalho (Ctrl+Shift+F9) abre o seletor".into(),
            );
            esc();
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    drop(app);
    unsafe {
        let _ = SetCursorPos(original.x, original.y);
    }
    r.lines.push(format!(
        "\n## Log do app (stdout/stderr)\n\n```text\n{}\n```",
        log.join("\n")
    ));
    r.lines
        .push(format!("\n**Resultado: {} falha(s).**", r.failures));
    fs::write(out.join("RELATORIO.md"), r.lines.join("\n")).unwrap();
    println!(
        "\n{} falha(s). Relatório: {}",
        r.failures,
        out.join("RELATORIO.md").display()
    );
    std::process::exit(if r.failures == 0 { 0 } else { 1 });
}
