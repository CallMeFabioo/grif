//! Small clipped overlays. Only the fixed shortcut glyphs below can become text.

use super::{Button, Direction, Point, RgbaFrame, Shortcut};

type Rgb = [u8; 3];
const INK: Rgb = [20, 25, 36];
const WHITE: Rgb = [250, 252, 255];

fn blend(frame: &mut RgbaFrame, x: i32, y: i32, color: Rgb, opacity: f32) {
    if x < 0 || y < 0 || x as u32 >= frame.width || y as u32 >= frame.height {
        return;
    }
    let offset = (y as usize * frame.width as usize + x as usize) * 4;
    for (channel, value) in frame.data[offset..offset + 3].iter_mut().zip(color) {
        let base = f32::from(*channel);
        *channel = (base + (f32::from(value) - base) * opacity).round() as u8;
    }
}

fn circle(frame: &mut RgbaFrame, (x, y): Point, radius: f32, fill: f32, color: Rgb, alpha: f32) {
    let extent = radius.ceil() as i32 + 3;
    for dy in -extent..=extent {
        for dx in -extent..=extent {
            let distance = ((dx * dx + dy * dy) as f32).sqrt() - radius;
            let edge = distance.abs();
            if edge < 2.5 {
                blend(
                    frame,
                    x + dx,
                    y + dy,
                    INK,
                    (2.5 - edge).min(1.0) * 0.75 * alpha,
                );
                blend(
                    frame,
                    x + dx,
                    y + dy,
                    color,
                    (1.6 - edge).clamp(0.0, 1.0) * alpha,
                );
            } else if fill > 0.0 && distance < 0.0 {
                blend(frame, x + dx, y + dy, color, fill * alpha);
            }
        }
    }
}

pub(super) fn halo(frame: &mut RgbaFrame, at: Point) {
    circle(frame, at, 19.0, 0.25, [255, 214, 51], 0.95);
}

pub(super) fn ring(frame: &mut RgbaFrame, at: Point, button: Button, phase: f32) {
    let radius = 10.0 + 24.0 * phase;
    let alpha = 1.0 - phase * phase;
    match button {
        Button::Left => circle(frame, at, radius, 0.0, [54, 201, 255], alpha),
        Button::Right => {
            for r in [radius, radius - 6.0] {
                circle(frame, at, r, 0.0, [255, 122, 156], alpha);
            }
        }
    }
}

pub(super) fn arrow(frame: &mut RgbaFrame, (x, y): Point, direction: Direction, phase: f32) {
    let (dx, dy) = match direction {
        Direction::Up => (0, -1),
        Direction::Down => (0, 1),
        Direction::Left => (-1, 0),
        Direction::Right => (1, 0),
    };
    let distance = 22 + (phase * 15.0) as i32;
    let center = |pos: i32, size: u32| pos.clamp(12, (size as i32 - 13).max(12));
    let cx = center(x + dx * distance, frame.width);
    let cy = center(y + dy * distance, frame.height);
    let alpha = 1.0 - phase * phase;
    for along in -12i32..=12 {
        for across in -12i32..=12 {
            let x = cx + along * dx - across * dy;
            let y = cy + along * dy + across * dx;
            if along * along + across * across <= 144 {
                blend(frame, x, y, INK, alpha * 0.88);
            }
            if ((-7..=5).contains(&along) && across.abs() <= 1)
                || (across.abs() <= 6 && (along + across.abs() - 6).abs() <= 1)
            {
                blend(frame, x, y, WHITE, alpha);
            }
        }
    }
}

pub(super) fn badge(frame: &mut RgbaFrame, key: Shortcut, alpha: f32) {
    // Five bits per row, 5x7 glyphs for Ctrl and the three allowed chords.
    const C: [u8; 7] = [14, 17, 16, 16, 16, 17, 14];
    let glyphs = [
        C,
        [8, 8, 30, 8, 8, 9, 6],
        [0, 0, 22, 25, 16, 16, 16],
        [12, 4, 4, 4, 4, 4, 14],
        [0, 4, 4, 31, 4, 4, 0],
        match key {
            Shortcut::Copy => C,
            Shortcut::Paste => [17, 17, 17, 17, 17, 10, 4],
            Shortcut::Undo => [31, 1, 2, 4, 8, 16, 31],
        },
    ];
    let (w, h) = (frame.width as i32, frame.height as i32);
    let scale = (w / 43).min(h / 15).min(3);
    if scale == 0 {
        return;
    }
    let (width, height) = (43 * scale, 13 * scale);
    let (left, top) = ((w - width) / 2, h - height - (h / 12).min(18));
    for y in 0..height {
        for x in 0..width {
            let corner_x = (2 * scale - x.min(width - 1 - x)).max(0);
            let corner_y = (2 * scale - y.min(height - 1 - y)).max(0);
            if corner_x * corner_x + corner_y * corner_y <= 4 * scale * scale {
                blend(frame, left + x, top + y, INK, alpha * 0.9);
            }
        }
    }
    for (index, glyph) in glyphs.iter().enumerate() {
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5 {
                if bits & (16 >> col) == 0 {
                    continue;
                }
                let x = left + (4 + index as i32 * 6 + col) * scale;
                let y = top + (3 + row as i32) * scale;
                for dy in 0..scale {
                    for dx in 0..scale {
                        blend(frame, x + dx, y + dy, WHITE, alpha);
                    }
                }
            }
        }
    }
}
