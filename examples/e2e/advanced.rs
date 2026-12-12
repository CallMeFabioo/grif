//! Exercise the shipping controls against the fixture. Save only to the private test directory.
use super::*;
use grif::{
    demo::DemoOptions,
    geometry::MonitorRect,
    session::Target,
    settings::Settings,
    ui::{indicator, preview},
};
use std::sync::atomic::AtomicBool;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::w;

fn wait(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn has_partial(dir: &Path) -> Result<bool, String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().extension().is_some_and(|ext| ext == "part") {
            return Ok(true);
        }
    }
    Ok(false)
}

fn begin(app: &AppProc, log: &mut Vec<String>, primary: MonitorGeometry) -> Result<(), String> {
    park_cursor(primary);
    hotkey();
    app.wait_for("TRACE -> Selecting", Duration::from_secs(4), log)
        .ok_or("Selector did not start")?;
    wait(750);
    // Never send typing to another application.
    let mut pid = 0;
    unsafe {
        let selector = FindWindowW(None, w!("Grif — Selection")).map_err(|e| e.to_string())?;
        GetWindowThreadProcessId(selector, Some(&mut pid));
        if selector != GetForegroundWindow() || pid != app.child.id() {
            return Err("Selector did not receive focus".into());
        }
    }
    Ok(())
}

/// Use the same layout as the installed app and confirm the click belongs
/// to the test process before sending input to the foreground desktop.
fn result_control(app: &AppProc, path: &Path, control: &str, editing: bool) -> Result<(), String> {
    use grif::ui::result::{self, Outcome, PreviewState, ResultUi};
    use std::sync::Arc;
    use windows::Win32::UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{IsWindowVisible, WindowFromPoint},
    };
    let mut ui = ResultUi::new(Arc::new(|_| {}), Arc::new(|_| {}));
    ui.set(Outcome::Saved(path.to_path_buf()));
    ui.can_repeat = true;
    ui.preview_state = PreviewState::Ready(preview::GifInfo {
        width: 360,
        height: 220,
        frames: 1,
        total_cs: 300,
        bytes: 512,
    });
    if editing {
        ui.begin_edit();
    }
    let mut rt = rune::Runtime::new(
        ui,
        result::view,
        result::SIZE,
        rune::Env {
            system_dark: true,
            scale: 1.0,
        },
    );
    rt.frame(0.);
    let (x, y) = rt
        .find(control)
        .ok_or_else(|| format!("Missing result control {control}"))?;
    let mut point = POINT::default();
    // SAFETY: query only window geometry and process IDs. The test never clicks background windows.
    unsafe {
        let hwnd = FindWindowW(None, w!("Grif")).map_err(|e| e.to_string())?;
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let scale = GetDpiForWindow(hwnd) as f32 / 96.;
        if pid != app.child.id()
            || !IsWindowVisible(hwnd).as_bool()
            || !ClientToScreen(hwnd, &mut point).as_bool()
        {
            return Err("The test result is not visible".into());
        }
        point.x += (x * scale).round() as i32;
        point.y += (y * scale).round() as i32;
        if WindowFromPoint(point) != hwnd {
            return Err(format!("Result control {control} is covered"));
        }
    }
    click(point.x, point.y);
    wait(260);
    Ok(())
}

fn pause_button(m: MonitorGeometry, area: MonitorRect) -> Result<(), String> {
    let layout = indicator::layout(&Target {
        hmonitor: 0,
        monitor: m,
        rect: area,
    });
    let px = |n: f32| (f64::from(n) * m.scale).round() as i32;
    let x = m.origin.0 + px(layout.window[0] + layout.pill[0] + 147.);
    let y = m.origin.1 + px(layout.window[1] + layout.pill[1] + 20.);
    move_to(x, y);
    wait(320);
    let window = indicator_window().ok_or("Recording controls are absent")?;
    if !window.visible
        || window.click_through
        || !(window.rect.0..window.rect.2).contains(&x)
        || !(window.rect.1..window.rect.3).contains(&y)
    {
        return Err("Pause or Resume did not receive the pointer".into());
    }
    click(x, y);
    Ok(())
}

pub(super) fn run(
    app_exe: &Path,
    fixture_exe: &Path,
    out: &Path,
    m: MonitorGeometry,
    log: &mut Vec<String>,
    r: &mut Report,
) -> Result<(), String> {
    let dir = out.join("advanced");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let config = dir.join("config.json");
    Settings {
        output_dir: dir.clone(),
        cursor: false,
        check_for_updates: false,
        max_duration_secs: 3,
        countdown_secs: 3,
        fps: 10,
        demo: DemoOptions {
            clicks: true,
            zoom: true,
            ..Default::default()
        },
        ..Default::default()
    }
    .save(&config)?;
    let app = AppProc::start(app_exe, &config, &[]);
    app.wait_for("READY", Duration::from_secs(20), log)
        .ok_or("No shortcut for advanced capture")?;
    let rect = centered(m, 360, 220);
    let mut fixture = fixture(fixture_exe, rect, 500, 0);
    let res = exercise(&app, &config, &dir, m, log, r);
    let _ = fixture.kill();
    let _ = fixture.wait();
    res
}

fn exercise(
    app: &AppProc,
    config: &Path,
    dir: &Path,
    m: MonitorGeometry,
    log: &mut Vec<String>,
    r: &mut Report,
) -> Result<(), String> {
    let (x, y, width, height) = centered(m, 360, 220);
    let area = MonitorRect {
        x: (x - m.origin.0) as u32,
        y: (y - m.origin.1) as u32,
        w: width as u32,
        h: height as u32,
    };
    let trial = Duration::from_secs(6);
    r.title("8. Countdown cancellation and click-to-select");
    begin(app, log, m)?;
    click(x + 170, y + 100);
    app.wait_for("TRACE -> Countdown", trial, log)
        .ok_or("Clicking the fixture did not start a countdown")?;
    wait(450);
    esc();
    app.wait_for("TRACE -> Idle", trial, log)
        .ok_or("Could not cancel countdown")?;
    r.check(
        gifs(dir).is_empty() && !has_partial(dir)?,
        "Esc cancelled the countdown without a GIF or a temporary file".into(),
    );

    r.title("9. Favorite, mask, click animation and pause on a static window");
    begin(app, log, m)?;
    chord(&[], VK_E);
    wait(100);
    click(x + 170, y + 100);
    wait(300);
    chord(&[], VK_F);
    chord(&[], VK_M);
    wait(180);
    drag((x + 24, y + 20), (x + 104, y + 70));
    chord(&[], VK_RETURN);
    app.wait_for("TRACE -> Countdown", trial, log)
        .ok_or("Could not confirm the masked region")?;
    let saved = fs::read(config.with_extension("favorites.json")).map_err(|e| e.to_string())?;
    let saved: serde_json::Value = serde_json::from_slice(&saved).map_err(|e| e.to_string())?;
    let region: MonitorRect =
        serde_json::from_value(saved[0]["rect"].clone()).map_err(|e| e.to_string())?;
    let masks: Vec<MonitorRect> =
        serde_json::from_value(saved[0]["masks"].clone()).map_err(|e| e.to_string())?;
    if area != region || masks.len() != 1 {
        return Err(format!(
            "Unexpected saved area {region:?} and masks {masks:?}"
        ));
    }
    r.note(format!(
        "Favorite reloaded with one crop-local mask {masks:?} and window bounds {region:?}."
    ));
    app.wait_for("TRACE -> Recording", trial, log)
        .ok_or("Countdown did not start capture")?;
    let start = Instant::now();
    wait(350);
    click(x + 235, y + 100);
    wait(420);
    pause_button(m, area)?;
    app.wait_for("TRACE -> Paused", trial, log)
        .ok_or("Pause click did not pause")?;
    wait(2400);
    if !gifs(dir).is_empty() {
        return Err("The duration limit advanced through pause".into());
    }
    pause_button(m, area)?;
    app.wait_for("TRACE -> Recording", trial, log)
        .ok_or("Resume click did not resume")?;
    let result = app
        .wait_for("RESULT", Duration::from_secs(18), log)
        .ok_or("No GIF after Resume")?;
    let path = result_path(&result).ok_or("No file name after Resume")?;
    let p = preview::decode(
        path,
        (360, 220),
        preview::BUDGET,
        &AtomicBool::new(false),
        |_, _, _| {},
    )?;
    r.check(
        p.info.total_cs == 300 && start.elapsed() > Duration::from_secs(5),
        format!(
            "Three seconds of active time after pause ({} cs)",
            p.info.total_cs
        ),
    );
    if (p.width, p.height) != (360, 220) {
        return Err("Captured the wrong window size".into());
    }
    r.check(
        p.info.frames > 1,
        "Click animated on a static screen".into(),
    );
    let mask = &masks[0];
    if mask.x.abs_diff(24) > 1
        || mask.y.abs_diff(20) > 1
        || mask.w.abs_diff(80) > 2
        || mask.h.abs_diff(50) > 2
    {
        return Err(format!("Mask coordinates differ from the drag: {mask:?}"));
    }
    r.check(
        p.frames.iter().all(|(pixels, _)| {
            let at = |x: u32, y: u32| ((y * 360 + x) * 4) as usize;
            (mask.y..mask.bottom()).all(|y| {
                (mask.x..mask.right()).all(|x| {
                    let i = at(x, y);
                    pixels[i..i + 3].iter().all(|v| *v < 10) && pixels[i + 3] == 255
                })
            }) && pixels[at(330, 170)] > 200
        }),
        "Every frame covers the mask, including zoom, while keeping unmasked fixture pixels".into(),
    );

    r.title("10. Repeat the protected area and save an edited copy");
    wait(1000);
    result_control(app, path, "again", false)?;
    app.wait_for("TRACE -> Countdown", trial, log)
        .ok_or("Record again did not begin a countdown")?;
    app.wait_for("TRACE -> Recording", trial, log)
        .ok_or("Record again did not start recording")?;
    let result = app
        .wait_for("RESULT", Duration::from_secs(18), log)
        .ok_or("Record again failed")?;
    let repeated = result_path(&result).ok_or("No repeated file name")?;
    let p = preview::decode(
        repeated,
        (360, 220),
        preview::BUDGET,
        &AtomicBool::new(false),
        |_, _, _| {},
    )?;
    let sample = (40 * 360 + 60) * 4;
    r.check(
        p.info.total_cs == 300
            && p.frames
                .iter()
                .all(|(px, _)| px.get(sample..sample + 4) == Some(&[0, 0, 0, 255][..])),
        "Record again preserved the privacy mask without a new selection".into(),
    );
    let before = fs::read(repeated).map_err(|e| e.to_string())?;
    wait(1050);
    result_control(app, repeated, "edit", false)?;
    result_control(app, repeated, "speed/segment3", true)?;
    result_control(app, repeated, "save", true)?;
    app.wait_for("TRACE event Preview", trial, log)
        .ok_or("The editor did not open an edited copy")?;
    let edited = repeated.with_file_name(format!(
        "{}-edited.gif",
        repeated.file_stem().unwrap().to_string_lossy()
    ));
    if !edited.is_file() {
        return Err("The editor did not save an adjacent GIF".into());
    }
    r.check(
        inspect(&edited, None).cs == 150 && fs::read(repeated).is_ok_and(|bytes| bytes == before),
        "2× playback halved the duration and left the source unchanged".into(),
    );

    r.title("11. Replay stays in memory until the shortcut saves the last ten seconds");
    let previous = gifs(dir).len();
    wait(450);
    begin(app, log, m)?;
    chord(&[], VK_R);
    wait(160);
    drag((x, y), (x + width, y + height));
    park_cursor(m);
    app.wait_for("TRACE -> Recording", trial, log)
        .ok_or("Replay failed to start")?;
    wait(10600);
    if has_partial(dir)?
        || gifs(dir).len() != previous
        || !indicator_window().is_some_and(|w| w.visible)
    {
        return Err("Replay stopped early or wrote to disk before Save".into());
    }
    hotkey();
    let result = app
        .wait_for("RESULT", Duration::from_secs(18), log)
        .ok_or("Replay did not finish")?;
    let path = result_path(&result).ok_or("No replay path")?;
    let saved = inspect(path, None);
    r.check(
        saved.cs == 1000 && gifs(dir).len() == previous + 1 && !has_partial(dir)?,
        format!(
            "Explicit save produced a ten-second replay ({} cs)",
            saved.cs
        ),
    );
    Ok(())
}
