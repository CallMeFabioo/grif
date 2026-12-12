use super::*;
use std::sync::mpsc::SyncSender;

fn crop() -> RgbaFrame {
    RgbaFrame {
        width: 160,
        height: 100,
        data: (0..100)
            .flat_map(|y| (0..160).flat_map(move |x| [x, y, 20, 255]))
            .collect(),
    }
}

fn pixel(frame: &RgbaFrame, x: usize, y: usize) -> [u8; 4] {
    frame.data.as_chunks::<4>().0[y * frame.width as usize + x]
}

// Use the real bounded queue with synthetic events. No Win32 calls in these tests.
fn fixture(options: DemoOptions) -> (Demo, SyncSender<Event>) {
    let (observer, tx) = Observer::channel();
    let demo = Demo {
        area: DesktopRect {
            x: -200,
            y: 0,
            w: 160,
            h: 100,
        },
        options,
        observer: Some(observer),
        effects: Effects::default(),
    };
    (demo, tx)
}

fn tick(demo: &mut Demo, ms: u64) -> RgbaFrame {
    let mut frame = crop();
    demo.apply(&mut frame, Duration::from_millis(ms));
    frame
}

#[test]
fn static_crop_shows_distinct_rings_that_expand_then_clear() {
    let (mut demo, tx) = fixture(DemoOptions {
        clicks: true,
        ..Default::default()
    });
    tx.send(Event::Click((40, 50), Button::Left)).unwrap();
    tx.send(Event::Click((120, 50), Button::Right)).unwrap();
    let start = tick(&mut demo, 0);
    let left = pixel(&start, 50, 50);
    let right = pixel(&start, 130, 50);
    assert!(left[2] > left[0] && right[0] > right[2]);
    let middle = tick(&mut demo, 240);
    assert_eq!(pixel(&middle, 50, 50), pixel(&crop(), 50, 50));
    assert_ne!(pixel(&middle, 62, 50), pixel(&crop(), 62, 50));
    assert_eq!(tick(&mut demo, 500), crop());
}

#[test]
fn zoom_keeps_click_fixed_retargets_without_jump_and_uses_only_current_masked_pixels() {
    let (mut demo, tx) = fixture(DemoOptions {
        zoom: true,
        ..Default::default()
    });
    tx.send(Event::Click((20, 80), Button::Left)).unwrap();
    assert_eq!(tick(&mut demo, 0), crop());
    let entering = tick(&mut demo, 125);
    let held = tick(&mut demo, 400);
    assert_eq!(pixel(&held, 20, 80), [20, 80, 20, 255]);
    assert!(pixel(&entering, 120, 20)[0] < 120);
    assert!(pixel(&entering, 120, 20)[0] > pixel(&held, 120, 20)[0]);
    assert_eq!(pixel(&held, 120, 20), [90, 38, 20, 255]);
    assert_eq!(pixel(&held, 0, 90), [6, 87, 20, 255]);
    tx.send(Event::Click((159, 0), Button::Right)).unwrap();
    assert_eq!(tick(&mut demo, 401), held);
    let mut masked = crop();
    masked.data.fill(0);
    demo.apply(&mut masked, Duration::from_millis(550));
    assert!(masked.data.iter().all(|&b| b == 0));
    let edge = tick(&mut demo, 800);
    assert_eq!(pixel(&edge, 159, 0), [159, 0, 20, 255]);
    assert_eq!(tick(&mut demo, 1800), crop());
}

#[test]
fn halo_clips_at_corner_and_wheel_direction_moves_the_arrow() {
    let mut frame = crop();
    let mut effects = Effects::default();
    effects.render(&mut frame, Some((0, 0)), Duration::ZERO);
    assert_ne!(pixel(&frame, 0, 0), pixel(&crop(), 0, 0));
    assert_eq!(pixel(&frame, 159, 0), pixel(&crop(), 159, 0));
    let (mut demo, tx) = fixture(DemoOptions {
        scroll: true,
        ..Default::default()
    });
    tx.send(Event::Scroll((80, 50), Direction::Up)).unwrap();
    let up = tick(&mut demo, 0);
    tx.send(Event::Scroll((80, 50), Direction::Down)).unwrap();
    let down = tick(&mut demo, 20);
    assert!(pixel(&up, 80, 28)[0] > 230 && pixel(&up, 80, 72)[0] < 100);
    assert!(pixel(&down, 80, 72)[0] > 230 && pixel(&down, 80, 28)[0] < 100);
    assert_eq!(tick(&mut demo, 600), crop());
}

#[test]
fn pause_disconnects_producer_and_drops_queued_and_visible_effects() {
    let (mut demo, tx) = fixture(DemoOptions {
        shortcuts: true,
        ..Default::default()
    });
    tx.send(Event::Shortcut(Shortcut::Copy)).unwrap();
    let copy = tick(&mut demo, 0);
    assert_ne!(copy, crop());
    tx.send(Event::Shortcut(Shortcut::Undo)).unwrap();
    assert_ne!(copy, tick(&mut demo, 100));
    tx.send(Event::Shortcut(Shortcut::Paste)).unwrap();
    demo.pause();
    assert!(tx.try_send(Event::Shortcut(Shortcut::Copy)).is_err());
    assert_eq!(tick(&mut demo, 101), crop());
    demo.observer = Some(Observer::channel().0);
    assert_eq!(tick(&mut demo, 102), crop());
}
