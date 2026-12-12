use std::sync::Arc;

use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::ui::kit;

fn setup(total: u64) -> Runtime<ResultUi> {
    let mut state = ResultUi::new(Arc::new(|_| {}), Arc::new(|_| {}));
    state.editor = Editor::new(total);
    let mut rt = Runtime::new(
        state,
        |s, cx| controls(s, kit::kit(cx.system_dark())),
        (520.0, HEIGHT),
        Env {
            system_dark: true,
            scale: 1.0,
        },
    );
    rt.frame(0.0);
    rt
}

fn press(rt: &mut Runtime<ResultUi>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
}

fn enter(rt: &mut Runtime<ResultUi>, key: &str, value: &str) {
    press(rt, key);
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            cmd: true,
            ctrl: true,
            ..Mods::default()
        },
    });
    rt.paste(value);
    rt.frame(0.1);
}

#[test]
fn precise_edits_keep_source_times_and_reset_discards_the_draft() {
    let mut rt = setup(578);
    enter(&mut rt, "start", "1.23");
    enter(&mut rt, "end", "4,5");
    assert_eq!(rt.state.editor.frame_time(), Some(449));
    press(&mut rt, "speed/segment2");
    press(&mut rt, "idle/segment3");
    press(&mut rt, "loop/segment3");
    enter(&mut rt, "plays", "12");
    enter(&mut rt, "freeze", ".75");
    assert_eq!(
        rt.state.editor.options().unwrap(),
        EditOptions {
            start_cs: 123,
            end_cs: Some(450),
            speed: Speed::OneAndHalf,
            inactivity: Inactivity::RemoveLong,
            looping: LoopMode::Plays(12),
            freeze_cs: 75,
        }
    );
    for key in ["png", "freeze", "plays", "idle", "save"] {
        let ([x, y, w, h], _) = rt.presented(key).unwrap();
        assert!(
            x >= 0.0 && y >= 0.0 && x + w <= 520.0 && y + h <= HEIGHT,
            "{key} outside editor"
        );
    }
    press(&mut rt, "reset");
    assert_eq!(rt.state.editor.options(), Ok(EditOptions::default()));
    assert!(rt.find("plays").is_none());
    assert_eq!(rt.state.editor.frame_time(), Some(0));
}

#[test]
fn trim_handles_clamp_to_one_tick_and_scrubbing_uses_the_whole_source() {
    let mut rt = setup(1000);
    let (x, y) = rt.find("timeline/in").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + TRACK / 4.0, y);
    rt.frame(0.1);
    rt.pointer_up(x + TRACK / 4.0, y);
    rt.frame(0.1);
    assert_eq!(rt.state.editor.range(), Ok((250, 1000)));
    let (right, y) = rt.find("timeline/out").unwrap();
    rt.pointer_down(right, y);
    rt.pointer_move(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(rt.state.editor.range(), Ok((250, 251)));
    assert_eq!(rt.state.editor.frame_time(), Some(250));
    press(&mut rt, "timeline");
    assert_eq!(rt.state.editor.frame_time(), Some(500));
    rt.key(Key::End.into());
    rt.frame(0.1);
    assert_eq!(rt.state.editor.frame_time(), Some(999));
}

#[test]
fn invalid_gif_and_png_drafts_are_independent() {
    let mut rt = setup(100);
    enter(&mut rt, "frame", "1.00");
    assert!(rt.state.editor.frame_time().is_none());
    assert!(rt.find("invalid").is_some());
    assert!(rt.state.editor.options().is_ok());
    enter(&mut rt, "frame", ".99");
    enter(&mut rt, "start", "1.00");
    assert!(rt.state.editor.options().is_err());
    assert_eq!(rt.state.editor.frame_time(), Some(99));
    enter(&mut rt, "start", "0.001");
    assert!(rt.state.editor.options().is_err());
    enter(&mut rt, "start", "0.01");
    press(&mut rt, "loop/segment3");
    enter(&mut rt, "plays", "65536");
    assert!(rt.state.editor.options().is_err());
    press(&mut rt, "loop/segment1");
    assert_eq!(
        rt.state.editor.options().unwrap().looping,
        LoopMode::Infinite
    );
}
