use super::*;
use crate::ui::preview;
use gif::{DisposalMethod, Encoder, Frame, Repeat};
use std::fs;

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("grif-opt-{}-{name}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root.join("recording.gif"))
    }

    fn files(&self) -> usize {
        fs::read_dir(self.0.parent().unwrap()).unwrap().count()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.parent().unwrap()).unwrap();
    }
}

fn patch(x: u16, y: u16, w: u16, h: u16, color: u8, delay: u16) -> Frame<'static> {
    Frame {
        left: x,
        top: y,
        width: w,
        height: h,
        buffer: vec![color; usize::from(w) * usize::from(h)].into(),
        delay,
        dispose: DisposalMethod::Keep,
        ..Frame::default()
    }
}

fn write_patches(path: &Path, frames: &[Frame<'_>]) {
    let colors = [255, 255, 255, 255, 0, 0, 0, 0, 255, 0, 0, 0];
    let mut enc = Encoder::new(File::create(path).unwrap(), 32, 20, &colors).unwrap();
    enc.set_repeat(Repeat::Finite(3)).unwrap();
    for frame in frames {
        enc.write_frame(frame).unwrap();
    }
    enc.into_inner().unwrap();
}

fn read(path: &Path) -> preview::Preview {
    preview::decode(
        path,
        (256, 256),
        preview::BUDGET,
        &AtomicBool::new(false),
        |_, _, _| {},
    )
    .unwrap()
}

#[test]
fn exact_limit_preserves_every_byte_and_avoids_name_collisions() {
    let input = Fixture::new("copy");
    write_patches(
        &input.0,
        &[patch(0, 0, 32, 20, 0, 9), patch(3, 5, 4, 4, 1, 21)],
    );
    let original = fs::read(&input.0).unwrap();
    let occupied = input.0.with_file_name("recording-optimized.gif");
    fs::write(&occupied, b"unrelated").unwrap();
    fs::create_dir(input.0.with_file_name("recording-optimized-2.gif")).unwrap();
    let mut copies = Vec::new();
    for cap in [original.len() as u64, 2_000_000, 5_000_000, 10_000_000] {
        let path = optimize(&input.0, cap, &AtomicBool::new(false)).unwrap();
        assert_eq!(path.parent(), input.0.parent());
        assert_ne!(path, input.0);
        assert!(!copies.contains(&path));
        assert_eq!(fs::read(&path).unwrap(), original);
        copies.push(path);
    }
    fs::write(&copies[0], b"edited copy").unwrap();
    assert_eq!(fs::read(&input.0).unwrap(), original);
    assert_eq!(fs::read(occupied).unwrap(), b"unrelated");
    assert_eq!(input.files(), 7);
}

#[test]
fn dropped_keep_patches_survive_in_later_samples_with_original_pause_and_loop_count() {
    let input = Fixture::new("patches");
    let mut frames = vec![patch(0, 0, 32, 20, 0, 2)];
    for x in 1..=16 {
        frames.push(patch(x, 5, 1, 4, 1, 2));
    }
    let mut last = patch(2, 6, 23, 2, 2, 131);
    last.transparent = Some(3);
    last.buffer.to_mut()[..15].fill(3);
    frames.push(last);
    write_patches(&input.0, &frames);
    let original = fs::read(&input.0).unwrap();
    let cap = 250;
    assert!(original.len() as u64 > cap);
    let path = optimize(&input.0, cap, &AtomicBool::new(false)).unwrap();
    assert!(fs::metadata(&path).unwrap().len() <= cap);
    assert_eq!(fs::read(&input.0).unwrap(), original);
    assert_eq!(input.files(), 2);
    assert_eq!(
        gif::Decoder::new(File::open(&path).unwrap())
            .unwrap()
            .repeat(),
        Repeat::Finite(3)
    );
    let result = read(&path);
    assert!((2..frames.len()).contains(&result.frames.len()));
    assert_eq!(result.info.total_cs, 165);
    assert_eq!((result.width, result.height), (32, 20));
    assert_eq!(result.frames.last().unwrap().1, 131);
    let source = read(&input.0);
    assert_eq!(
        result.frames.first().unwrap().0,
        source.frames.first().unwrap().0
    );
    assert_eq!(
        result.frames.last().unwrap().0,
        source.frames.last().unwrap().0
    );
}

#[test]
fn long_holds_and_disposals_survive_reencoding() {
    let input = Fixture::new("disposals");
    let mut frames = vec![patch(0, 0, 32, 20, 0, 10_000); 7];
    let mut red = patch(4, 6, 8, 5, 1, 11);
    red.dispose = DisposalMethod::Previous;
    let mut blue = patch(22, 3, 7, 13, 2, 14);
    blue.dispose = DisposalMethod::Background;
    frames.extend([red, blue, patch(1, 1, 5, 5, 3, 17)]);
    write_patches(&input.0, &frames);
    let source = read(&input.0);
    let path = optimize(&input.0, source.info.bytes - 1, &AtomicBool::new(false)).unwrap();
    let result = read(&path);
    assert_eq!(result.info.total_cs, 70_042);
    assert_eq!(
        result.frames.last_chunk::<3>(),
        source.frames.last_chunk::<3>()
    );
}

#[test]
fn noisy_motion_requires_smaller_frames_and_retains_duration() {
    let input = Fixture::new("noise");
    let colors: Vec<_> = (0..=255u8)
        .flat_map(|v| [v, v.rotate_left(3), v.rotate_right(2)])
        .collect();
    let mut enc = Encoder::new(File::create(&input.0).unwrap(), 160, 100, &colors).unwrap();
    enc.set_repeat(Repeat::Infinite).unwrap();
    let mut seed = 42u32;
    for delay in [6, 7, 6, 7, 7, 6, 7, 77] {
        let mut frame = patch(0, 0, 160, 100, 0, delay);
        for value in frame.buffer.to_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *value = (seed >> 24) as u8;
        }
        enc.write_frame(&frame).unwrap();
    }
    enc.into_inner().unwrap();
    let cap = 8_123;
    let path = optimize(&input.0, cap, &AtomicBool::new(false)).unwrap();
    let result = read(&path);
    assert!(result.info.bytes <= cap);
    assert!(result.width < 160 && result.height < 100);
    assert_eq!(result.width * 5, result.height * 8);
    assert!(result.frames.len() >= 2);
    assert_eq!(result.info.total_cs, 123);
    assert_eq!(
        gif::Decoder::new(File::open(path).unwrap())
            .unwrap()
            .repeat(),
        Repeat::Infinite
    );
}

#[test]
fn failed_exports_leave_only_the_original() {
    let input = Fixture::new("errors");
    write_patches(
        &input.0,
        &[patch(0, 0, 32, 20, 0, 9), patch(3, 5, 4, 4, 1, 21)],
    );
    let mut original = fs::read(&input.0).unwrap();
    for (cap, cancelled) in [(0, false), (34, false), (2_000_000, true)] {
        assert!(optimize(&input.0, cap, &AtomicBool::new(cancelled)).is_err());
        assert_eq!(input.files(), 1);
        assert_eq!(fs::read(&input.0).unwrap(), original);
    }
    original.pop(); // remove the GIF trailer
    fs::write(&input.0, &original).unwrap();
    assert!(optimize(&input.0, 2_000_000, &AtomicBool::new(false)).is_err());
    assert_eq!(input.files(), 1);
    assert_eq!(fs::read(&input.0).unwrap(), original);
}
