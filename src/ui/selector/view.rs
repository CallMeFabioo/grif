use rune::tok::type_;
use rune::{Color, Cursor, Cx, Drag, El, Tx, col, el, row, text};

use super::{LogicalPoint, Mode, MonitorRect, Selector};

/// Lightweight, so live content remains visible while choosing the area.
pub const MASK: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.2,
};
const ACCENT: Color = Color {
    r: 0.95,
    g: 0.25,
    b: 0.25,
    a: 1.0,
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> El {
    el().absolute(x, y).size(w.max(0.0), h.max(0.0))
}

fn button(key: &str, label: &str, active: bool, action: fn(&mut Selector)) -> El {
    el().key(key)
        .cursor(Cursor::Pointer)
        .preserve_focus_on_press(true)
        .px(10.0)
        .py(6.0)
        .radius(6.0)
        .fill(if active {
            ACCENT
        } else {
            Color::WHITE.alpha(0.12)
        })
        .hover(Color::WHITE.alpha(0.25))
        .child(
            text(label.to_owned())
                .font(type_::TITLE)
                .color(Color::WHITE),
        )
        .on_press(action)
}

fn toolbar(s: &Selector) -> El {
    let mut panel = col()
        .key("hint")
        .center_y()
        .gap(7.0)
        .padding(10.0)
        .radius(10.0)
        .fill(Color::BLACK.alpha(0.88));
    if let Some(message) = &s.message {
        panel = panel.child(text(message.clone()).font(type_::TITLE).color(Color::WHITE));
    }
    let hint = if s.draft.rect.is_some() {
        let mut actions = row().gap(6.0).center_y();
        let masking = s.draft.mode == Mode::Mask;
        if s.confirmation.is_some() {
            actions = actions
                .child(button(
                    "replay",
                    &s.replay_secs
                        .map_or_else(|| "Replay · R".into(), |n| format!("Last {n}s · R")),
                    s.replay_secs.is_some(),
                    Selector::replay,
                ))
                .child(button(
                    "mask",
                    if masking { "Mask on · M" } else { "Mask · M" },
                    masking,
                    Selector::toggle_mask,
                ))
                .child(button(
                    "favorite",
                    if s.draft.favorite {
                        "★ Favorite · F"
                    } else {
                        "☆ Favorite · F"
                    },
                    s.draft.favorite,
                    Selector::star,
                ));
            if !s.draft.masks.is_empty() {
                actions = actions.child(button("undo", "Undo · Ctrl+Z", false, Selector::undo));
            }
        }
        panel = panel.child(actions.child(button(
            "record",
            if s.replay_secs.is_some() {
                "Arm · Enter"
            } else {
                "Record · Enter"
            },
            true,
            Selector::confirm,
        )));
        if masking {
            "Drag inside to hide pixels · H moves controls · Esc cancels"
        } else {
            "Drag or arrows to move · Shift + arrows to resize · H moves controls · Esc cancels"
        }
    } else {
        let title = if s.draft.mode == Mode::Quick {
            "Drag or click a window to record · E to edit first · Esc cancels"
        } else {
            "Drag or click a window to edit · E for quick recording · Esc cancels"
        };
        panel = panel.child(text(title).font(type_::TITLE).color(Color::WHITE));
        if let Some(n) = s.replay_secs {
            panel = panel.child(
                text(format!("Replay · last {n} s · R to change or turn off"))
                    .font(type_::TITLE)
                    .color(ACCENT),
            );
        }
        "Shift 16:9   ·   1  640×360    2  800×600    3  1280×720   ·   R  Replay"
    };
    panel.child(text(hint).font(type_::LABEL).color(Color::WHITE.alpha(0.8)))
}

fn selection(
    mut root: El,
    s: &Selector,
    [vw, vh]: [f32; 2],
    crop: MonitorRect,
    mask: Option<MonitorRect>,
) -> El {
    let [x, y, w, h] = s.monitor.to_logical(crop);
    let right = x + w;
    let bottom = y + h;
    root = root
        .child(rect(0.0, 0.0, vw, y).fill(MASK))
        .child(rect(0.0, bottom, vw, vh - bottom).fill(MASK))
        .child(rect(0.0, y, x, h).fill(MASK))
        .child(rect(right, y, vw - right, h).fill(MASK))
        .child(rect(x, y, w, h).key("selection").border(2.0, ACCENT));
    for (i, &m) in s.draft.masks.iter().chain(mask.iter()).enumerate() {
        let [mx, my, mw, mh] = s.monitor.to_logical(m);
        root = root.child(
            rect(x + mx, y + my, mw, mh)
                .key(format!("mask-{i}"))
                .fill(Color::BLACK),
        );
    }
    let label_y = if bottom + 30.0 < vh {
        bottom + 6.0
    } else {
        (y - 24.0).max(0.0)
    };
    let dims = format!("{} × {} px", crop.w, crop.h);
    root.child(
        el().key("dims")
            .absolute(x.min((vw - 130.0).max(0.0)), label_y)
            .px(6.0)
            .py(2.0)
            .radius(4.0)
            .fill(Color::BLACK.alpha(0.85))
            .child(text(dims).font(type_::LABEL).color(Color::WHITE)),
    )
}

pub fn view(s: &Selector, cx: &mut Cx<Selector>) -> El {
    let [vw, vh] = cx.layout_size("root").unwrap_or([
        (f64::from(s.monitor.size.0) / s.monitor.scale) as f32,
        (f64::from(s.monitor.size.1) / s.monitor.scale) as f32,
    ]);
    let mut root = el()
        .key("root")
        .w_full()
        .h_full()
        .cursor(Cursor::Crosshair)
        .on_drag(|s: &mut Selector, d: &mut Drag, tx: &mut Tx| s.on_drag(d, tx.mods().shift));
    #[cfg(windows)]
    if s.id.is_some() && s.draft.rect.is_none() && s.drag.is_none() {
        root = root.on_pointer_move_local(|s: &mut Selector, p, tx| {
            // Only native input has an arrival timestamp. A headless run never inspects the desktop.
            if tx.input_time().is_some() && s.drag.is_none() && s.draft.rect.is_none() {
                let (x, y) = s.monitor.pixel(LogicalPoint { x: p.x, y: p.y });
                let (ox, oy) = s.monitor.origin;
                s.hover = super::window::at(s.monitor, (ox + x as i32, oy + y as i32));
            }
        });
    }
    let preview = s.drag.and_then(|(a, b)| s.drag_rect(a, b));
    let (crop, mask) = if s.draft.mode == Mode::Mask {
        (s.draft.rect, preview)
    } else {
        (preview.or(s.draft.rect).or(s.hover), None)
    };
    root = match crop {
        Some(r) => selection(root, s, [vw, vh], r, mask),
        None => root.child(rect(0.0, 0.0, vw, vh).fill(MASK)),
    };
    if s.drag.is_none() {
        let y = if s.draft.toolbar_top {
            0.0
        } else {
            (vh - 110.0).max(0.0)
        };
        root = root.child(rect(0.0, y, vw, 110.0).center().child(toolbar(s)));
    }
    root
}
