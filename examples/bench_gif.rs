//! Run with `cargo run --locked --release --example bench_gif`.
//! Stream deterministic synthetic frames through the old full-frame path and
//! the recording worker. Compare decoded, composited sRGB against the source.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

use grif::encoder::{EncoderWorker, RgbaFrame};
use grif::output::TempGif;
use grif::timeline::Timed;

const W: usize = 384;
const H: usize = 216;
const FRAMES: usize = 24;
const SPEED: i32 = 10;
const DELAY: u16 = 7;

#[derive(Clone, Copy, Debug)]
enum Scene {
    TextCursor,
    GradientCursor,
    AnimatedGradient,
}

impl Scene {
    fn frame(self, n: usize) -> RgbaFrame {
        let mut data = Vec::with_capacity(W * H * 4);
        for y in 0..H {
            for x in 0..W {
                let rgb = match self {
                    Self::TextCursor => text(x, y),
                    Self::GradientCursor => gradient(x, y, 0),
                    Self::AnimatedGradient => gradient(x, y, n),
                };
                data.extend_from_slice(&rgb);
                data.push(255);
            }
        }
        if !matches!(self, Self::AnimatedGradient) {
            // Move a white, black-bordered pointer over previously drawn pixels.
            for y in 0..16 {
                for x in 0..=y / 2 {
                    let i = ((24 + n * 7 + y) * W + 12 + n * 15 + x) * 4;
                    let border = x == 0 || x == y / 2 || y == 15;
                    data[i..i + 3].fill(if border { 0 } else { 255 });
                }
            }
        }
        RgbaFrame {
            width: W as u32,
            height: H as u32,
            data,
        }
    }
}

fn gradient(x: usize, y: usize, n: usize) -> [u8; 3] {
    [
        (x * 180 / W + 3 * n) as u8,
        (y * 200 / H + 2 * n) as u8,
        (220 - (x + y) * 160 / (W + H) + n) as u8,
    ]
}

// Four 5×7 glyphs, sampled at fractional positions with bilinear filtering
// to generate text edges at a range of coverage levels on a dark background.
fn text(x: usize, y: usize) -> [u8; 3] {
    const GLYPHS: [[u8; 7]; 4] = [
        [14, 17, 16, 23, 17, 17, 14],
        [30, 17, 17, 30, 20, 18, 17],
        [14, 4, 4, 4, 4, 4, 14],
        [31, 16, 16, 30, 16, 16, 16],
    ];
    let row = y / 18;
    let col = x / 14;
    let glyph = GLYPHS[col % 4];
    let u = x % 14 * 8 + row;
    let v = y % 18 * 8 + col % 16;
    let sample = |i: usize, j: usize| -> usize {
        usize::from((1..=5).contains(&i) && (1..=7).contains(&j) && glyph[j - 1] & (32 >> i) != 0)
    };
    let (a, b) = (u % 16, v % 16);
    let (i, j) = (u / 16, v / 16);
    let coverage = sample(i, j) * (16 - a) * (16 - b)
        + sample(i + 1, j) * a * (16 - b)
        + sample(i, j + 1) * (16 - a) * b
        + sample(i + 1, j + 1) * a * b;
    let ink = [
        [220, 230, 240],
        [90, 180, 255],
        [240, 150, 100],
        [160, 230, 140],
    ][row % 4];
    ink.map(|c| (24 + (c - 24) * coverage / 256) as u8)
}

fn full_frames(file: File, scene: Scene) {
    let mut enc = gif::Encoder::new(BufWriter::new(file), W as u16, H as u16, &[]).unwrap();
    enc.set_repeat(gif::Repeat::Infinite).unwrap();
    for n in 0..FRAMES {
        let mut f =
            gif::Frame::from_rgba_speed(W as u16, H as u16, &mut scene.frame(n).data, SPEED);
        f.delay = DELAY;
        f.dispose = gif::DisposalMethod::Keep;
        enc.write_frame(&f).unwrap();
    }
    let mut out = enc.into_inner().unwrap();
    out.flush().unwrap();
    out.get_ref().sync_all().unwrap();
}

fn recording(file: File, scene: Scene) {
    let worker = EncoderWorker::spawn(file, W as u32, H as u32, 2, SPEED);
    for n in 0..FRAMES {
        worker
            .tx
            .send(Timed {
                frame: scene.frame(n),
                start_cs: n as u64 * u64::from(DELAY),
                delay_cs: DELAY,
            })
            .unwrap();
    }
    let stats = worker.finish().unwrap();
    assert_eq!(stats.frames, FRAMES as u64);
    assert_eq!(stats.total_cs, FRAMES as u64 * u64::from(DELAY));
}

fn measure(path: &Path, scene: Scene) -> (u64, f64) {
    let file = File::open(path).unwrap();
    let bytes = file.metadata().unwrap().len();
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let mut dec = opts.read_info(BufReader::new(file)).unwrap();
    assert_eq!((dec.width(), dec.height()), (W as u16, H as u16));
    let mut canvas = vec![[0; 4]; W * H];
    let mut squared_error = 0u64;
    for n in 0..FRAMES {
        let f = dec.read_next_frame().unwrap().unwrap();
        assert_eq!(f.delay, DELAY);
        assert_eq!(f.dispose, gif::DisposalMethod::Keep);
        for (i, &pixel) in f.buffer.as_chunks::<4>().0.iter().enumerate() {
            let x = f.left as usize + i % f.width as usize;
            let y = f.top as usize + i / f.width as usize;
            if pixel[3] != 0 {
                canvas[y * W + x] = pixel;
            }
        }
        let source = scene.frame(n);
        for (actual, expected) in canvas.iter().zip(source.data.as_chunks::<4>().0) {
            assert_eq!(actual[3], 255);
            for c in 0..3 {
                squared_error += u64::from(actual[c].abs_diff(expected[c])).pow(2);
            }
        }
    }
    assert!(dec.read_next_frame().unwrap().is_none());
    (
        bytes,
        (squared_error as f64 / (FRAMES * W * H * 3) as f64).sqrt(),
    )
}

fn main() {
    println!("{W}x{H}, {FRAMES} frames, {DELAY} cs/frame, speed {SPEED}, RGB RMSE (0-255)");
    for scene in [
        Scene::TextCursor,
        Scene::GradientCursor,
        Scene::AnimatedGradient,
    ] {
        let run = |encode: fn(File, Scene)| {
            let (tmp, file) = TempGif::create(&std::env::temp_dir(), 0).unwrap();
            encode(file, scene);
            measure(tmp.path(), scene)
        };
        let (before, old_error) = run(full_frames);
        let (after, error) = run(recording);
        println!(
            "{scene:?}: {before} -> {after} bytes ({:+.2}%), RMSE {old_error:.4} -> {error:.4}",
            100.0 * (after as f64 / before as f64 - 1.0)
        );
    }
}
