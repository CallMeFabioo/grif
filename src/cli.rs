//! Command-line mode to test capture without UI:
//! `grif --record-region X,Y,W,H --seconds SECONDS [--output-dir OUTPUT_FOLDER] [--no-cursor] [--fps N]`.
//! X,Y,W,H in global physical desktop pixels.

use std::path::PathBuf;
use std::time::Duration;

use crate::capture::{CaptureOptions, Recording, local_stamp, monitor_at, monitor_geometry};
use crate::geometry::MonitorRect;
use crate::session::Target;

pub fn parse_rect(s: &str) -> Option<(i32, i32, u32, u32)> {
    let v: Vec<i64> = s
        .split(',')
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    match v[..] {
        [x, y, w, h] if w > 0 && h > 0 => Some((x as i32, y as i32, w as u32, h as u32)),
        _ => None,
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Returns `Some(exit code)` if CLI mode was used.
pub fn run(args: &[String]) -> Option<i32> {
    let rect = arg(args, "--record-region")?;
    Some(match record(args, &rect) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    })
}

fn record(args: &[String], rect: &str) -> Result<(), String> {
    crate::platform::enable_dpi_awareness();
    let (x, y, w, h) = parse_rect(rect).ok_or("invalid region; use X,Y,W,H")?;
    let secs: f64 = arg(args, "--seconds")
        .and_then(|s| s.parse().ok())
        .unwrap_or(3.0);
    let fps: u32 = arg(args, "--fps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(15);
    let dir = arg(args, "--output-dir")
        .map(PathBuf::from)
        .unwrap_or_else(crate::settings::default_output_dir);
    let hmonitor = monitor_at(x, y).ok_or("no monitor at this point")?;
    let monitor = monitor_geometry(hmonitor).ok_or("monitor unavailable")?;
    let (lx, ly) = ((x - monitor.origin.0) as u32, (y - monitor.origin.1) as u32);
    if lx + w > monitor.size.0 || ly + h > monitor.size.1 {
        return Err("the region must fit within a single monitor".into());
    }
    let target = Target {
        hmonitor,
        monitor,
        rect: MonitorRect { x: lx, y: ly, w, h },
    };
    let opts = CaptureOptions {
        fps,
        cursor: !args.iter().any(|a| a == "--no-cursor"),
        demo: Default::default(),
        masks: Vec::new(),
        replay_secs: None,
    };
    let notify = std::sync::Arc::new(|msg: String| eprintln!("capture: {msg}"));
    let rec = Recording::start(target, opts, &dir, 1, notify)?;
    std::thread::sleep(Duration::from_secs_f64(secs));
    let seen = rec.frames_seen();
    let done = rec.stop(local_stamp())?;
    println!(
        "{{\"file\":{:?},\"frames_received\":{seen},\"gif_frames\":{},\"duration_cs\":{},\"coalesced\":{}}}",
        done.path.display().to_string(),
        done.stats.frames,
        done.stats.total_cs,
        done.coalesced
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn region_is_parsed() {
        assert_eq!(
            super::parse_rect("-10, 20,300,40"),
            Some((-10, 20, 300, 40))
        );
        assert_eq!(super::parse_rect("1,2,0,4"), None);
        assert_eq!(super::parse_rect("1,2,3"), None);
    }
}
