//! Quick edits for the saved GIF. Times always refer to the source, even at another speed.

use rune::{Cursor, Drag, El, LiveRegion, Phase, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, TextInput};

use super::result::ResultUi;
use crate::edit::{EditOptions, Inactivity, LoopMode, Speed};

/// Includes padding. The result window is 520 logical points wide.
pub const HEIGHT: f32 = 264.0;
const HANDLE: f32 = 12.0;
const TRACK: f32 = 480.0 - 2.0 * HANDLE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditAction {
    Save(EditOptions),
    Png(u64),
    Seek(u64),
    Back,
}

pub struct Editor {
    duration: u64,
    start: TextEdit,
    end: TextEdit,
    frame: TextEdit,
    freeze: TextEdit,
    speed: Speed,
    inactivity: Inactivity,
    /// None uses the count in the adjacent field.
    looping: Option<LoopMode>,
    plays: TextEdit,
}

fn seconds(cs: u64) -> String {
    format!("{}.{:02}", cs / 100, cs % 100)
}

/// Parse decimal seconds exactly. Allow a comma for decimal-comma keyboards.
fn time(field: &TextEdit) -> Option<u64> {
    let raw = field.text.trim();
    let (whole, fraction) = raw.split_once(['.', ',']).unwrap_or((raw, ""));
    if (whole.is_empty() && fraction.is_empty())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
        || fraction.len() > 2
    {
        return None;
    }
    let secs = if whole.is_empty() {
        0
    } else {
        whole.parse::<u64>().ok()?
    };
    let cs = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<u64>().ok()? * 10,
        _ => fraction.parse().ok()?,
    };
    secs.checked_mul(100)?.checked_add(cs)
}

impl Editor {
    pub fn new(duration_cs: u64) -> Self {
        Self {
            duration: duration_cs,
            start: TextEdit::new("0.00"),
            end: TextEdit::new(seconds(duration_cs)),
            frame: TextEdit::new("0.00"),
            freeze: TextEdit::new("0.00"),
            speed: Speed::Normal,
            inactivity: Inactivity::Original,
            looping: Some(LoopMode::Original),
            plays: TextEdit::new("3"),
        }
    }

    fn range(&self) -> Result<(u64, u64), &'static str> {
        let (Some(start), Some(end)) = (time(&self.start), time(&self.end)) else {
            return Err("Use seconds with up to two decimal places.");
        };
        if start >= end {
            return Err("Start must be earlier than end.");
        }
        if end > self.duration {
            return Err("End exceeds the GIF duration.");
        }
        Ok((start, end))
    }

    fn frame_time(&self) -> Option<u64> {
        time(&self.frame).filter(|&at| at < self.duration)
    }

    fn plays(&self) -> Option<u16> {
        self.plays.text.trim().parse().ok().filter(|&n| n > 0)
    }

    fn freeze_time(&self) -> Option<u64> {
        time(&self.freeze).filter(|&cs| cs < u64::from(u32::MAX))
    }

    fn options(&self) -> Result<EditOptions, &'static str> {
        let (start, end) = self.range()?;
        let looping = match self.looping {
            Some(mode) => mode,
            None => LoopMode::Plays(
                self.plays()
                    .ok_or("Custom plays must be from 1 to 65535.")?,
            ),
        };
        Ok(EditOptions {
            start_cs: start,
            end_cs: (end != self.duration).then_some(end),
            speed: self.speed,
            looping,
            freeze_cs: self
                .freeze_time()
                .ok_or("Enter a freeze time in seconds, such as 0.50.")?,
            inactivity: self.inactivity,
        })
    }
}

#[derive(Clone, Copy)]
enum Position {
    Start,
    End,
    Frame,
}

impl Position {
    fn field(self, editor: &mut Editor) -> &mut TextEdit {
        match self {
            Self::Start => &mut editor.start,
            Self::End => &mut editor.end,
            Self::Frame => &mut editor.frame,
        }
    }

    fn preview(self, s: &mut ResultUi) {
        let e = &mut s.editor;
        let at = match self {
            Self::Start => e.range().ok().map(|(start, _)| start),
            Self::End => e.range().ok().map(|(_, end)| end - 1),
            Self::Frame => e.frame_time(),
        };
        if let Some(at) = at {
            if !matches!(self, Self::Frame) {
                e.frame.replace_text(seconds(at));
            }
            s.submit_edit(EditAction::Seek(at));
        }
    }

    fn set(self, s: &mut ResultUi, at: u64) {
        self.field(&mut s.editor).replace_text(seconds(at));
        self.preview(s);
    }
}

fn timeline(e: &Editor, k: &Kit) -> El {
    let x = |cs: u64| HANDLE + TRACK * cs as f32 / e.duration.max(1) as f32;
    let last = e.duration.saturating_sub(1);
    let frame = e.frame_time().unwrap_or(0);
    let mut bar = el().key("timeline").size(TRACK + 2.0 * HANDLE, 24.0).child(
        el().absolute(HANDLE, 4.0)
            .size(TRACK, 16.0)
            .radius(3.0)
            .fill(k.c.layer_03),
    );
    if let Ok((start, end)) = e.range() {
        bar = bar.child(
            el().absolute(x(start), 4.0)
                .size(x(end) - x(start), 16.0)
                .fill(k.c.text_accent.alpha(0.32)),
        );
        for (key, label, position, left, at, min, max) in [
            (
                "in",
                "Trim start",
                Position::Start,
                x(start) - HANDLE,
                start,
                0,
                end - 1,
            ),
            (
                "out",
                "Trim end",
                Position::End,
                x(end),
                end,
                start + 1,
                e.duration,
            ),
        ] {
            bar = bar.child(
                el().key(key)
                    .label(label)
                    .absolute(left, 0.0)
                    .size(HANDLE, 24.0)
                    .radius(3.0)
                    .fill(k.c.text_accent)
                    .center()
                    .cursor(Cursor::ResizeColumn)
                    .focus_ring(2.0, 1.0, k.c.border_focus)
                    .range_value(at as f64, min as f64, max as f64)
                    .range_step(1.0)
                    .on_step(move |s: &mut ResultUi, delta, _| {
                        position.set(s, at.saturating_add_signed(delta.into()).clamp(min, max))
                    })
                    .on_step_limit(move |s: &mut ResultUi, high, _| {
                        position.set(s, if high { max } else { min })
                    })
                    .on_drag(move |s: &mut ResultUi, d: &mut Drag, _: &mut Tx| {
                        if d.phase == Phase::Down {
                            d.data = at as f32;
                        }
                        let offset = if d.cancelled() {
                            0.0
                        } else {
                            d.dx / TRACK * s.editor.duration as f32
                        };
                        let next = (d.data + offset).round() as u64;
                        position.set(s, next.clamp(min, max));
                    })
                    .child(el().size(2.0, 10.0).radius(1.0).fill(k.c.bg_base)),
            );
        }
    }
    // Keep the hit area under the two handles, even at a one-centisecond selection.
    bar.child(
        el().key("cursor")
            .absolute(x(frame) - 1.0, 0.0)
            .size(2.0, 24.0)
            .fill(k.c.text_base)
            .a11y_hidden(),
    )
    .cursor(Cursor::Pointer)
    .label("Preview frame")
    .range_value(frame as f64, 0.0, last as f64)
    .range_step(1.0)
    .focus_ring(2.0, 1.0, k.c.border_focus)
    .on_step(move |s: &mut ResultUi, delta, _| {
        Position::Frame.set(s, frame.saturating_add_signed(delta.into()).min(last))
    })
    .on_step_limit(move |s: &mut ResultUi, high, _| {
        Position::Frame.set(s, if high { last } else { 0 })
    })
    .on_drag(move |s: &mut ResultUi, d: &mut Drag, _: &mut Tx| {
        if d.phase == Phase::Down {
            d.data = frame as f32;
        }
        let next = if d.cancelled() {
            d.data
        } else {
            (d.x - HANDLE) / TRACK * s.editor.duration as f32
        };
        Position::Frame.set(s, (next.round() as u64).min(last));
    })
}

fn label(k: &Kit, title: &'static str) -> El {
    text(title).font(k.ty.ui_medium).color(k.c.text_base)
}

fn seconds_input(k: &Kit, label: &str, field: &TextEdit) -> TextInput {
    TextInput::new(field)
        .label(format!("{label} in seconds"))
        .width(Some(78.0))
        .trailing(text("s").font(k.ty.small).color(k.c.text_muted))
}

fn timing(e: &Editor, k: &Kit) -> El {
    let mut fields = row().w_full().center_y().gap(6.0);
    for (key, title, position, field) in [
        ("start", "Start", Position::Start, &e.start),
        ("end", "End", Position::End, &e.end),
        ("frame", "Frame", Position::Frame, &e.frame),
    ] {
        let input = seconds_input(k, title, field)
            .invalid(match position {
                Position::Frame => e.frame_time().is_none(),
                _ => e.range().is_err(),
            })
            .on_edit(move |s: &mut ResultUi| position.field(&mut s.editor))
            .on_change(move |s: &mut ResultUi, _| position.preview(s))
            .build(k);
        fields = fields
            .child(label(k, title))
            .child(el().key(key).child(input))
            .child(el().grow(1.0));
    }
    fields.child(
        el().key("png").child(
            Button::new("Save PNG")
                .disabled(e.frame_time().is_none())
                .help("Save the selected source frame as a PNG")
                .on_press(|s: &mut ResultUi| {
                    if let Some(at) = s.editor.frame_time() {
                        s.submit_edit(EditAction::Png(at));
                    }
                })
                .build(k),
        ),
    )
}

fn choices<T: Copy + Eq + 'static, const N: usize>(
    k: &Kit,
    title: &str,
    width: f32,
    choices: [(&str, T); N],
    current: T,
    set: fn(&mut Editor, T),
) -> El {
    let values = choices.map(|(_, v)| v);
    SegmentedControl::new(
        &choices.map(|(name, _)| name),
        values.iter().position(|v| *v == current),
    )
    .label(title)
    .width(Some(width))
    .on_pick(move |s: &mut ResultUi, i, _| set(&mut s.editor, values[i]))
    .build(k)
}

fn setting(k: &Kit, title: &'static str, key: &'static str, control: El) -> El {
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(el().w(72.0).child(label(k, title)))
        .child(el().key(key).child(control))
}

pub fn controls(s: &ResultUi, k: &Kit) -> El {
    let e = &s.editor;
    let speed = choices(
        k,
        "Playback speed",
        228.0,
        [
            ("0.5×", Speed::Half),
            ("1×", Speed::Normal),
            ("1.5×", Speed::OneAndHalf),
            ("2×", Speed::Double),
        ],
        e.speed,
        |e, v| e.speed = v,
    );
    let freeze = seconds_input(k, "Freeze last frame", &e.freeze)
        .invalid(e.freeze_time().is_none())
        .on_edit(|s: &mut ResultUi| &mut s.editor.freeze)
        .build(k);
    let loops = choices(
        k,
        "Looping",
        308.0,
        [
            ("Original", Some(LoopMode::Original)),
            ("Infinite", Some(LoopMode::Infinite)),
            ("Once", Some(LoopMode::Once)),
            ("Custom", None),
        ],
        e.looping,
        |e, v| e.looping = v,
    );
    let mut looping = setting(k, "Loop", "loop", loops);
    if e.looping.is_none() {
        looping = looping.child(
            el().key("plays").child(
                TextInput::new(&e.plays)
                    .label("Total plays")
                    .width(Some(84.0))
                    .invalid(e.plays().is_none())
                    .trailing(text("×").font(k.ty.small).color(k.c.text_muted))
                    .on_edit(|s: &mut ResultUi| &mut s.editor.plays)
                    .build(k),
            ),
        );
    }
    let idle = choices(
        k,
        "Inactive frames",
        400.0,
        [
            ("Original", Inactivity::Original),
            ("Max 1 s", Inactivity::Limit1s),
            ("Max 0.5 s", Inactivity::Limit500ms),
            ("Shorten", Inactivity::RemoveLong),
        ],
        e.inactivity,
        |e, v| e.inactivity = v,
    );
    let options = e.options();
    let message = match options {
        Err(error) => Err(error),
        _ if e.frame_time().is_none() => Err("Choose a frame before the end of the GIF."),
        Ok(opt) => Ok(format!(
            "{} s selected  ·  {} s total",
            seconds(opt.end_cs.unwrap_or(e.duration) - opt.start_cs),
            seconds(e.duration)
        )),
    };
    let status = match message {
        Ok(detail) => {
            if let Some(error) = &s.notice {
                text(error.clone())
                    .key("export-error")
                    .color(k.c.danger.fg)
                    .truncate()
            } else {
                text(detail).color(k.c.text_muted)
            }
        }
        Err(error) => text(error)
            .key("invalid")
            .color(k.c.danger.fg)
            .live_region(LiveRegion::Polite),
    };
    col()
        .key("editor")
        .w_full()
        .h(HEIGHT)
        .px(20.0)
        .py(14.0)
        .gap(9.0)
        .fill(k.c.bg_deep)
        .child(timeline(e, k))
        .child(timing(e, k))
        .child(
            setting(k, "Speed", "speed", speed)
                .child(el().grow(1.0))
                .child(label(k, "Freeze end"))
                .child(el().key("freeze").child(freeze)),
        )
        .child(looping)
        .child(
            setting(k, "Idle time", "idle", idle).help(
                "Shorten reduces pauses over 0.5 s to 0.1 s before playback speed is applied.",
            ),
        )
        .child(status.font(k.ty.small.lh(16.0)))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    el().key("back").child(
                        Button::new("Back")
                            .variant(ButtonVariant::Ghost)
                            .on_press(|s: &mut ResultUi| s.submit_edit(EditAction::Back))
                            .build(k),
                    ),
                )
                .child(el().grow(1.0))
                .child(
                    el().key("reset").child(
                        Button::new("Reset")
                            .variant(ButtonVariant::Neutral)
                            .on_press(|s: &mut ResultUi| {
                                s.editor = Editor::new(s.editor.duration);
                                Position::Frame.preview(s);
                            })
                            .build(k),
                    ),
                )
                .child(
                    el().key("save").child(
                        Button::new("Save GIF copy")
                            .variant(ButtonVariant::Contrast)
                            .disabled(options.is_err())
                            .on_press(|s: &mut ResultUi| {
                                if let Ok(options) = s.editor.options() {
                                    s.submit_edit(EditAction::Save(options));
                                }
                            })
                            .build(k),
                    ),
                ),
        )
}

#[cfg(test)]
mod tests;
