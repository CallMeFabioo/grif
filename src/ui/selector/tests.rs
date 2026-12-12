use super::*;
use rune::{Env, Runtime};
use std::sync::Mutex;

fn runtime(events: Arc<Mutex<Vec<Event>>>, scale: f64) -> Runtime<Selector> {
    let sink: Sink = Arc::new(move |e| events.lock().unwrap().push(e));
    let mut s = Selector::new(sink);
    s.reset(
        SessionId(9),
        77,
        MonitorGeometry {
            origin: (-1600, 0),
            size: ((800.0 * scale) as u32, (600.0 * scale) as u32),
            scale,
        },
        (1920, 1200),
    );
    let env = Env {
        system_dark: true,
        scale: scale as f32,
    };
    let mut rt = Runtime::new(s, view, (800.0, 600.0), env);
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    rt
}

#[test]
fn drag_and_drop_confirms_region_in_monitor_pixels() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut rt = runtime(events.clone(), 1.5);
    rt.pointer_down(300.0, 200.0);
    rt.pointer_move(200.0, 150.0);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("selection").is_some(),
        "rectangle visible during drag"
    );
    rt.pointer_move(100.0, 100.0);
    rt.pointer_up(100.0, 100.0);
    rt.frame(1.0 / 60.0);
    let ev = events.lock().unwrap();
    let Event::SelectionConfirmed { id, target } = &ev[0] else {
        panic!("{ev:?}")
    };
    assert_eq!(*id, SessionId(9));
    assert_eq!(target.hmonitor, 77);
    assert_eq!(
        (target.rect.x, target.rect.y, target.rect.w, target.rect.h),
        (150, 150, 300, 150)
    );
}

#[test]
fn esc_cancels() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut rt = runtime(events.clone(), 1.0);
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Default::default(),
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(
        events.lock().unwrap()[0],
        Event::SelectionCancelled { id: SessionId(9) }
    );
    assert!(rt.state.id.is_none());
}

/// Reuse the selector after moving to a different display. A release from the
/// old drag must not confirm a selection on the new monitor.
#[tear_pbt::test(runs = 2000)]
fn switching_monitors_discards_the_old_drag_and_uses_the_new_dpi() {
    use crate::geometry::MonitorRect;
    use tear_pbt::prelude::*;

    let display = r#gen::tuple((
        r#gen::i32_range(-8000..=8000),
        r#gen::i32_range(-4320..=4320),
        r#gen::u32_range(4..=8),
    ));
    // Reuse the Rune runtime across trials, as the resident application does.
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut rt = runtime(events.clone(), 1.5);
    let initial = rt.state.monitor;
    property(
        (display, r#gen::u32_range(20..=500)),
        |_cx, ((x, y, dpi), w)| {
            events.lock().unwrap().clear();
            rt.state.reset(SessionId(9), 77, initial, (1920, 1200));
            rt.frame(0.0);
            rt.pointer_down(30.0, 40.0);
            rt.pointer_move(80.0, 90.0);
            rt.frame(1.0 / 60.0);
            prop_assert!(rt.state.drag.is_some());
            let monitor = MonitorGeometry {
                origin: (x, y),
                size: (800 * dpi / 4, 600 * dpi / 4),
                scale: f64::from(dpi) / 4.0,
            };
            rt.state.reset(SessionId(10), 123, monitor, (1920, 1200));
            rt.pointer_up(100.0, 100.0);
            rt.pointer_down(100.0 + w as f32, 200.0);
            rt.pointer_move(100.0, 80.0);
            rt.pointer_up(100.0, 80.0);
            rt.frame(1.0 / 60.0);
            let expected = Event::SelectionConfirmed {
                id: SessionId(10),
                target: Target {
                    hmonitor: 123,
                    monitor,
                    rect: MonitorRect {
                        x: 25 * dpi,
                        y: 20 * dpi,
                        w: (w * dpi + 2) / 4,
                        h: 30 * dpi,
                    },
                },
            };
            let received = events.lock().unwrap();
            prop_assert_eq!(received.as_slice(), &[expected]);
        },
    )
    .check();
}

#[test]
fn click_without_drag_does_not_confirm() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut rt = runtime(events.clone(), 1.0);
    rt.pointer_down(50.0, 50.0);
    rt.pointer_up(50.0, 50.0);
    rt.frame(1.0 / 60.0);
    assert!(events.lock().unwrap().is_empty());
    assert_eq!(rt.state.id, Some(SessionId(9)));
}

fn key(rt: &mut Runtime<Selector>, key: Key, shift: bool) {
    rt.key(KeyEvent {
        key,
        mods: rune::Mods {
            shift,
            ..Default::default()
        },
    });
    rt.frame(0.016);
}

fn drag(rt: &mut Runtime<Selector>, a: (f32, f32), b: (f32, f32)) {
    rt.pointer_down(a.0, a.1);
    rt.pointer_move(b.0, b.1);
    rt.pointer_up(b.0, b.1);
    rt.frame(0.016);
}

fn press(rt: &mut Runtime<Selector>, name: &str) {
    let p = rt
        .find(name)
        .unwrap_or_else(|| panic!("missing control {name}"));
    drag(rt, p, p);
}

fn rect(x: u32, y: u32, w: u32, h: u32) -> MonitorRect {
    MonitorRect { x, y, w, h }
}

#[test]
fn window_click_respects_limits_and_confirms_only_the_highlighted_area() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut rt = runtime(events.clone(), 1.25);
    rt.state.max = (800, 600);
    rt.state.hover = Some(rect(0, 0, 900, 500));
    drag(&mut rt, (50.0, 50.0), (50.0, 50.0));
    assert!(events.lock().unwrap().is_empty());
    assert!(rt.state.message.as_ref().unwrap().contains("800×600"));
    let frame = rect(20, 30, 500, 400);
    rt.state.hover = Some(frame);
    rt.pointer_down(50.0, 50.0);
    rt.pointer_move(250.0, 160.0);
    rt.pointer_up(50.0, 50.0);
    rt.frame(0.016);
    assert!(events.lock().unwrap().is_empty(), "abandoned drag");
    rt.state.hover = Some(frame);
    drag(&mut rt, (50.0, 50.0), (50.0, 50.0));
    let events = events.lock().unwrap();
    let [Event::SelectionConfirmed { target, .. }] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!(target.rect, frame);
}

#[test]
fn shift_drag_backwards_keeps_the_anchor_and_exact_ratio_on_fractional_dpi() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut rt = runtime(events.clone(), 1.25);
    rt.physical_input(rune::PhysicalInput::Modifiers(rune::Mods {
        shift: true,
        ..Default::default()
    }));
    drag(&mut rt, (400.0, 320.0), (100.0, 80.0));
    let events = events.lock().unwrap();
    let [Event::SelectionConfirmed { target, .. }] = events.as_slice() else {
        panic!("{events:?}")
    };
    let r = target.rect;
    assert_eq!((r.right(), r.bottom()), (500, 400));
    assert_eq!(r.w * 9, r.h * 16);
    assert!((360..=375).contains(&r.w));
}

#[test]
fn presets_are_physical_and_keyboard_adjustments_do_not_round_trip_through_dpi() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut rt = runtime(events.clone(), 1.5);
    key(&mut rt, Key::Text("3".into()), false);
    assert!(rt.state.message.is_some(), "larger than display");
    assert!(rt.state.draft.rect.is_none());
    key(&mut rt, Key::Text("1".into()), false);
    assert_eq!(rt.state.draft.rect, Some(rect(280, 270, 640, 360)));
    key(&mut rt, Key::Text("2".into()), false);
    drag(&mut rt, (200.0, 150.0), (100.0, 100.0));
    key(&mut rt, Key::Left, false);
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Right, true);
    key(&mut rt, Key::Up, true);
    assert!(events.lock().unwrap().is_empty());
    press(&mut rt, "record");
    let events = events.lock().unwrap();
    let [Event::SelectionConfirmed { target, .. }] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!(target.rect, rect(49, 76, 801, 599));
}

#[test]
fn editing_sends_one_atomic_result_with_clipped_crop_local_masks_and_star() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut rt = runtime(events.clone(), 1.5);
    let (send, recv) = std::sync::mpsc::channel();
    rt.state.confirmation = Some(Arc::new(move |choice| {
        send.send(choice).unwrap();
    }));
    key(&mut rt, Key::Text("e".into()), false);
    drag(&mut rt, (100.0, 100.0), (500.0, 400.0));
    press(&mut rt, "favorite");
    press(&mut rt, "replay");
    key(&mut rt, Key::Text("r".into()), false);
    press(&mut rt, "mask");
    drag(&mut rt, (120.0, 150.0), (90.0, 90.0));
    drag(&mut rt, (480.0, 380.0), (600.0, 450.0));
    drag(&mut rt, (300.0, 210.0), (350.0, 240.0));
    assert!(rt.find("mask-2").is_some());
    press(&mut rt, "undo");
    assert!(rt.find("mask-2").is_none());
    key(&mut rt, Key::Left, true);
    assert!(rt.state.message.is_some(), "shrinking would cut a mask");
    assert!(recv.try_recv().is_err());
    key(&mut rt, Key::Enter, false);
    key(&mut rt, Key::Enter, false);
    let Confirmation {
        id,
        target,
        masks,
        favorite: star,
        replay_secs,
    } = recv.try_recv().unwrap();
    assert_eq!(replay_secs, Some(20));
    assert_eq!((id, target.hmonitor), (SessionId(9), 77));
    assert_eq!(target.rect, rect(150, 150, 600, 450));
    assert_eq!(masks, [rect(0, 0, 30, 75), rect(570, 420, 30, 30)]);
    assert!(star);
    assert!(recv.try_recv().is_err());
    assert!(events.lock().unwrap().is_empty());
}

#[test]
fn loading_favorites_rejects_bad_masks_and_waits_for_explicit_confirmation() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut rt = runtime(events.clone(), 1.0);
    let (send, recv) = std::sync::mpsc::channel();
    rt.state.confirmation = Some(Arc::new(move |c| {
        assert_eq!(c.replay_secs, None);
        send.send((c.id, c.target.rect, c.masks, c.favorite))
            .unwrap();
    }));
    let area = rect(50, 50, 320, 180);
    let mask = rect(290, 0, 30, 10);
    for bad in [
        rect(u32::MAX, 0, 8, 8),
        rect(300, 0, 21, 10),
        rect(0, 0, 0, 1),
    ] {
        assert!(rt.state.load_favorite(area, vec![bad]).is_err());
    }
    assert!(
        rt.state
            .load_favorite(rect(500, 0, 320, 180), vec![mask])
            .is_err()
    );
    rt.update(|s, _| s.load_favorite(area, vec![mask]).unwrap());
    rt.frame(0.016);
    assert!(rt.find("mask-0").is_some());
    assert!(recv.try_recv().is_err());
    key(&mut rt, Key::Text("f".into()), false);
    key(&mut rt, Key::Right, false);
    key(&mut rt, Key::Enter, false);
    assert_eq!(
        recv.try_recv().unwrap(),
        (SessionId(9), rect(51, 50, 320, 180), vec![mask], false)
    );

    rt.state
        .reset(SessionId(10), 77, rt.state.monitor, rt.state.max);
    rt.state.load_favorite(area, vec![mask]).unwrap();
    key(&mut rt, Key::Escape, false);
    assert_eq!(
        *events.lock().unwrap(),
        [Event::SelectionCancelled { id: SessionId(10) }]
    );
    rt.state
        .reset(SessionId(11), 77, rt.state.monitor, rt.state.max);
    drag(&mut rt, (10.0, 10.0), (100.0, 80.0));
    assert_eq!(
        recv.try_recv().unwrap(),
        (SessionId(11), rect(10, 10, 90, 70), vec![], false)
    );
}
