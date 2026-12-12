use super::*;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

const STAMP: Stamp = Stamp {
    year: 2026,
    month: 12,
    day: 12,
    hour: 10,
    minute: 11,
    second: 12,
};

fn dir(name: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("grif-replay-{name}-{}-{nonce}", std::process::id()))
}

fn frame(red: u8) -> RgbaFrame {
    RgbaFrame {
        width: 32,
        height: 16,
        data: [red, 0, 0, 255].repeat(32 * 16),
    }
}

fn replay(dir: &Path, seconds: u32) -> Replay {
    Replay::new(dir, 1, PipelineConfig::new(32, 16, 15), seconds).unwrap()
}

fn decode(done: Finished) -> Vec<(u8, u16)> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options
        .read_info(fs::File::open(&done.path).unwrap())
        .unwrap();
    let mut result = Vec::new();
    while let Some(f) = decoder.read_next_frame().unwrap() {
        assert_eq!((f.width, f.height), (32, 16));
        assert_eq!(f.dispose, gif::DisposalMethod::Keep);
        assert!(f.delay >= 2);
        let red = f.buffer[0];
        assert_eq!(&*f.buffer, &frame(red).data);
        result.push((red, f.delay));
    }
    assert_eq!(done.stats.frames, result.len() as u64);
    assert_eq!(
        done.stats.total_cs,
        result.iter().map(|x| u64::from(x.1)).sum::<u64>()
    );
    drop(decoder);
    fs::remove_file(&done.path).unwrap();
    // Also checks that no other file (including a .part) was left behind.
    fs::remove_dir(done.path.parent().unwrap()).unwrap();
    result
}

#[test]
fn saves_only_the_window_after_hours_armed_including_static_overlap() {
    let d = dir("clip");
    let mut r = replay(&d, 10);
    r.push(frame(1), Duration::ZERO).unwrap();
    r.push(frame(2), Duration::from_secs(3599)).unwrap();
    r.push(frame(3), Duration::from_millis(3_602_349)).unwrap();
    r.push(frame(3), Duration::from_secs(3605)).unwrap();
    assert!(!d.exists());
    let done = r.finish(Duration::from_millis(3_610_154), STAMP).unwrap();
    // Round the transition 2195 ms after the cutoff, not two rounded session times.
    assert_eq!(decode(done), [(2, 220), (3, 780)]);
}

#[test]
fn exact_cutoff_and_shutdown_callbacks_cannot_leak_into_the_gif() {
    let d = dir("edges");
    let mut r = replay(&d, 20);
    for (red, t) in [(1, 0), (2, 8), (3, 10), (4, 28), (5, 29)] {
        r.push(frame(red), Duration::from_secs(t)).unwrap();
    }
    assert_eq!(
        decode(r.finish(Duration::from_secs(28), STAMP).unwrap()),
        [(2, 200), (3, 1800)]
    );
}

#[test]
fn static_screen_needs_no_new_frame_even_after_a_day() {
    let mut r = replay(&dir("static"), 30);
    r.push(frame(42), Duration::from_millis(22)).unwrap();
    assert_eq!(
        decode(r.finish(Duration::from_secs(86400), STAMP).unwrap()),
        [(42, 3000)]
    );
}

#[test]
fn short_session_and_sub_centisecond_tail_preserve_total_and_latest_pixels() {
    let mut r = replay(&dir("short"), 10);
    r.push(frame(1), Duration::ZERO).unwrap();
    r.push(frame(2), Duration::from_millis(999)).unwrap();
    assert_eq!(
        decode(r.finish(Duration::from_secs(1), STAMP).unwrap()),
        [(1, 98), (2, 2)]
    );
}

#[test]
fn saturation_does_not_extend_an_expired_frame_or_lose_the_latest_change() {
    let mut r = replay(&dir("busy"), 10);
    r.push(frame(1), Duration::ZERO).unwrap();
    r.push(frame(2), Duration::from_secs(1)).unwrap();
    // Hold the receiver with no free slots so every attempted send returns Full.
    let (full, _rx) = mpsc::sync_channel(0);
    let tx = std::mem::replace(&mut r.worker.as_mut().unwrap().tx, full);
    for i in 2..=8 {
        r.push(frame(i), Duration::from_secs(i.into())).unwrap();
    }
    r.worker.as_mut().unwrap().tx = tx;
    r.push(frame(9), Duration::from_secs(9)).unwrap();
    let done = r.finish(Duration::from_secs(12), STAMP).unwrap();
    assert!(done.coalesced > 0);
    assert_eq!(decode(done), [(8, 700), (9, 300)]);
}

#[test]
fn compressed_history_thins_motion_across_the_window_within_budget() {
    let mut history = History::new(1024);
    for i in 0..100 {
        let at = Duration::from_millis(i * 100);
        history.add(
            Segment {
                sample: Sample {
                    frame: frame(i as u8),
                    at,
                },
                end: at + Duration::from_millis(100),
            },
            10,
        );
        let allocated = history
            .frames
            .iter()
            .map(|f| {
                let std::borrow::Cow::Owned(data) = &f.frame.buffer else {
                    panic!("borrowed pixels")
                };
                data.capacity() + f.frame.palette.as_ref().unwrap().capacity() + size_of::<Entry>()
            })
            .sum::<usize>();
        assert!(allocated <= 1024);
    }
    assert!(history.frames.front().unwrap().end <= Duration::from_secs(5));
    assert_eq!(
        history.frames.back().unwrap().frame.palette.as_deref(),
        Some(&[99, 0, 0][..])
    );
    history.trim(Duration::from_secs(10));
    assert!(history.frames.is_empty());
    assert_eq!(history.bytes, 0);
}

#[test]
fn cancellation_errors_and_empty_sessions_never_create_the_output_directory() {
    let d = dir("discard");
    let mut r = replay(&d, 10);
    for i in 0..20 {
        r.push(frame(i), Duration::from_secs(i.into())).unwrap();
    }
    assert!(!d.exists());
    drop(r);
    assert!(!d.exists());
    assert!(
        replay(&d, 20)
            .finish(Duration::from_secs(1), STAMP)
            .is_err()
    );
    let mut cfg = PipelineConfig::new(32, 16, 15);
    assert!(Replay::new(&d, 1, cfg, 11).is_err());
    cfg.queue_budget = 32 * 16 * 4 - 1;
    assert!(Replay::new(&d, 1, cfg, 10).is_err());
    let mut invalid = frame(1);
    invalid.data.pop();
    assert!(replay(&d, 10).push(invalid, Duration::ZERO).is_err());
    assert!(!d.exists());
}
