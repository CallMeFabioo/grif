//! Reads a GIF and describes its contents to verify a recording:
//! dimensions, frame count, total duration, and the fixture palette's color sequence
//! with the duration of each segment. Also counts "unexpected" pixels outside the palette,
//! which could indicate a selector, mask, or indicator captured by mistake.
//!
//! `cargo run --example verify_gif -- FILE.gif [--png-dir OUTPUT_DIR]`

use std::fs::File;

const PALETTE: [[u8; 3]; 6] = [
    [230, 30, 30],
    [30, 200, 60],
    [30, 80, 230],
    [240, 220, 20],
    [200, 40, 220],
    [20, 210, 220],
];
const COLOR_NAMES: [&str; 6] = ["red", "green", "blue", "yellow", "magenta", "cyan"];

fn nearest(px: &[u8]) -> (usize, i32) {
    PALETTE
        .iter()
        .enumerate()
        .map(|(i, c)| {
            (
                i,
                (0..3)
                    .map(|k| (i32::from(px[k]) - i32::from(c[k])).abs())
                    .max()
                    .unwrap(),
            )
        })
        .min_by_key(|x| x.1)
        .unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = &args[0];
    let png_dir = args
        .iter()
        .position(|a| a == "--png-dir")
        .map(|i| args[i + 1].clone());
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let mut d = opts
        .read_info(File::open(path).expect("open GIF"))
        .expect("read GIF");
    let (w, h) = (d.width(), d.height());
    let mut canvas = vec![0u8; w as usize * h as usize * 4];
    let mut segments: Vec<(usize, u32)> = Vec::new();
    let (mut frames, mut duration_cs, mut unexpected_pixels, mut total_pixels) =
        (0u32, 0u32, 0u64, 0u64);
    while let Some(f) = d.read_next_frame().expect("frame") {
        // Composition: frames drawn on the canvas (disposal Keep).
        for y in 0..f.height as usize {
            for x in 0..f.width as usize {
                let s = (y * f.width as usize + x) * 4;
                if f.buffer[s + 3] == 0 {
                    continue;
                }
                let dst = ((y + f.top as usize) * w as usize + x + f.left as usize) * 4;
                canvas[dst..dst + 4].copy_from_slice(&f.buffer[s..s + 4]);
            }
        }
        let mut votes = [0u64; 6];
        for px in canvas.as_chunks::<4>().0 {
            let (i, dist) = nearest(px);
            total_pixels += 1;
            if dist > 40 {
                unexpected_pixels += 1;
            } else {
                votes[i] += 1;
            }
        }
        let color = (0..6).max_by_key(|&i| votes[i]).unwrap();
        match segments.last_mut() {
            Some((c, dur)) if *c == color => *dur += u32::from(f.delay),
            _ => segments.push((color, u32::from(f.delay))),
        }
        if let Some(dir) = &png_dir {
            std::fs::create_dir_all(dir).unwrap();
            let file = File::create(format!("{dir}/frame-{frames:03}.png")).unwrap();
            let mut enc = png::Encoder::new(file, u32::from(w), u32::from(h));
            enc.set_color(png::ColorType::Rgba);
            enc.write_header()
                .unwrap()
                .write_image_data(&canvas)
                .unwrap();
        }
        frames += 1;
        duration_cs += u32::from(f.delay);
    }
    let segments_json: Vec<String> = segments
        .iter()
        .map(|(c, d)| format!("{{\"color\":\"{}\",\"duration_cs\":{d}}}", COLOR_NAMES[*c]))
        .collect();
    println!(
        "{{\"width\":{w},\"height\":{h},\"frames\":{frames},\"duration_cs\":{duration_cs},\"pixels_outside_palette_pct\":{:.3},\"segments\":[{}]}}",
        unexpected_pixels as f64 * 100.0 / total_pixels.max(1) as f64,
        segments_json.join(",")
    );
}
