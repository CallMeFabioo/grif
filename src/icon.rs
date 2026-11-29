//! The application icon: a red rounded square with white selection corners and a record dot.
//!
//! Drawn on a 32-unit grid with 4×4 samples per pixel. The same drawing serves the tray, the
//! About window, and (as `assets/grif.ico`) the executable. A test keeps the committed `.ico`
//! equal to this drawing; `GRIF_WRITE_ICO=1 cargo test icon` writes it again after a change.

/// Draws the icon at `size` × `size`, straight RGBA.
pub fn app_icon(size: u32) -> (u32, Vec<u8>) {
    const SAMPLES: u32 = 4;
    let unit = 32.0 / size as f32;
    // One unit, or one pixel when a pixel is larger than a unit.
    let stroke = unit.max(1.0);
    // Rounded square: radius 5 units at the corners.
    let inside_square = |u: f32, v: f32| {
        let (cu, cv) = (u.min(32.0 - u), v.min(32.0 - v));
        let radius = 5.0;
        !(cu < radius
            && cv < radius
            && (radius - cu).powi(2) + (radius - cv).powi(2) > radius * radius)
    };
    // Selection corners: two strokes per axis, at 8..8+stroke and 24-stroke..24 units.
    let edge = |w: f32| (8.0..8.0 + stroke).contains(&w) || (24.0 - stroke..24.0).contains(&w);
    let near = |w: f32| (8.0..14.0).contains(&w) || (18.0..24.0).contains(&w);
    // Record dot: radius 3 units at the center.
    let inside_dot = |u: f32, v: f32| (u - 16.0).powi(2) + (v - 16.0).powi(2) <= 9.0;

    let mut pixels = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let (mut filled, mut white) = (0u32, 0u32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let u = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) * unit;
                    let v = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) * unit;
                    if !inside_square(u, v) {
                        continue;
                    }
                    filled += 1;
                    if (edge(u) && near(v)) || (edge(v) && near(u)) || inside_dot(u, v) {
                        white += 1;
                    }
                }
            }
            if filled == 0 {
                continue;
            }
            let white = white as f32 / filled as f32;
            let mix = |c: u8| (f32::from(c) + (255.0 - f32::from(c)) * white).round() as u8;
            let alpha = (filled * 255 / (SAMPLES * SAMPLES)) as u8;
            let i = ((y * size + x) * 4) as usize;
            pixels[i..i + 4].copy_from_slice(&[mix(0xEB), mix(0x32), mix(0x32), alpha]);
        }
    }
    (size, pixels)
}

#[cfg(test)]
/// The sizes Windows asks an application icon for.
const ICO_SIZES: [u32; 8] = [16, 20, 24, 32, 48, 64, 128, 256];

/// A Windows `.ico` holding the icon at each of `sizes` (at most 256). Small sizes (<= 32 px)
/// stay uncompressed 32-bit DIBs; larger ones (48 px and up) are PNG-encoded as Windows Vista+
/// expects, keeping the embedded icon around tens of KB instead of hundreds.
#[cfg(test)]
fn ico(sizes: &[u32]) -> Vec<u8> {
    use std::io::Write;

    let images: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&size| {
            let (_, rgba) = app_icon(size);
            let data = if size >= 48 {
                let mut png = Vec::new();
                {
                    let mut encoder = png::Encoder::new(&mut png, size, size);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.set_depth(png::BitDepth::Eight);
                    let mut writer = encoder.write_header().expect("encode icon PNG header");
                    writer
                        .write_image_data(&rgba)
                        .expect("encode icon PNG pixels");
                }
                png
            } else {
                let mut dib = Vec::new();
                // BITMAPINFOHEADER; the height counts the colour rows and the mask rows.
                for value in [40u32, size, size * 2] {
                    dib.extend_from_slice(&value.to_le_bytes());
                }
                dib.extend_from_slice(&1u16.to_le_bytes());
                dib.extend_from_slice(&32u16.to_le_bytes());
                for _ in 0..6 {
                    dib.extend_from_slice(&0u32.to_le_bytes());
                }
                // BGRA rows, bottom-up.
                for y in (0..size).rev() {
                    for x in 0..size {
                        let i = ((y * size + x) * 4) as usize;
                        dib.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
                    }
                }
                // The AND mask, unused beside alpha: zero rows padded to 4 bytes.
                let row = size.div_ceil(32) * 4;
                dib.extend(std::iter::repeat_n(0u8, (row * size) as usize));
                dib
            };
            (size, data)
        })
        .collect();

    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, data) in &images {
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in images {
        out.write_all(&data).expect("write icon image");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    }

    #[test]
    fn the_icon_has_round_corners_a_record_dot_and_selection_corners() {
        for size in [16, 24, 32] {
            let (width, pixels) = app_icon(size);
            assert_eq!(width, size);
            assert!(
                at(&pixels, size, 0, 0)[3] < 64,
                "{size}: the corner is cut (anti-aliased)"
            );
            assert_eq!(
                at(&pixels, size, size / 2, size / 2),
                [255, 255, 255, 255],
                "{size}: the center is the record dot"
            );
            let mark = 8 * size / 32;
            assert_eq!(
                at(&pixels, size, mark, mark + 1),
                [255, 255, 255, 255],
                "{size}: the top-left selection corner is white"
            );
            assert_eq!(
                at(&pixels, size, size / 2, size / 4),
                [0xEB, 0x32, 0x32, 255],
                "{size}: the field is red"
            );
        }
    }

    #[test]
    fn the_committed_ico_matches_the_drawing() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("grif.ico");
        let drawn = ico(&ICO_SIZES);
        if std::env::var_os("GRIF_WRITE_ICO").is_some() {
            std::fs::create_dir_all(path.parent().expect("assets folder")).expect("create assets");
            std::fs::write(&path, &drawn).expect("write grif.ico");
        }
        let committed = std::fs::read(&path).unwrap_or_default();
        assert!(
            committed == drawn,
            "{} differs from the drawing: run `GRIF_WRITE_ICO=1 cargo test icon`",
            path.display()
        );
    }

    #[test]
    fn the_ico_lists_every_size() {
        let ico = ico(&ICO_SIZES);
        assert_eq!(&ico[..6], &[0, 0, 1, 0, ICO_SIZES.len() as u8, 0]);
        assert_eq!(
            ico[6 + 16 * (ICO_SIZES.len() - 1)],
            0,
            "256 px is written as 0"
        );
        let first = u32::from_le_bytes(ico[18..22].try_into().unwrap()) as usize;
        assert_eq!(
            first,
            6 + 16 * ICO_SIZES.len(),
            "the first image follows the directory"
        );
    }
}
