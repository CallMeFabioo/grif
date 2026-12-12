use super::*;
use gif::DisposalMethod::{Background, Keep, Previous};
use std::fs;
use std::io::BufReader;
use std::sync::atomic::AtomicUsize;

const PALETTE: &[u8] = &[255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const EMPTY: [u8; 4] = [0; 4];

struct Fixture(PathBuf);

impl Fixture {
    fn new(frames: &[Frame<'_>]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "grif-edit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let input = dir.join("á.gif");
        let mut encoder = gif::Encoder::new(File::create(&input).unwrap(), 3, 2, PALETTE).unwrap();
        encoder.set_repeat(Repeat::Finite(4)).unwrap();
        for frame in frames {
            encoder.write_frame(frame).unwrap();
        }
        encoder.into_inner().unwrap();
        Self(input)
    }

    fn edit(&self, options: EditOptions) -> PathBuf {
        edit(&self.0, &options, &AtomicBool::new(false)).unwrap()
    }

    fn assert_only_original(&self) {
        assert_eq!(fs::read_dir(self.0.parent().unwrap()).unwrap().count(), 1);
        assert!(self.0.is_file());
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.parent().unwrap()).unwrap();
    }
}

fn solid(index: u8, delay: u16) -> Frame<'static> {
    Frame {
        width: 3,
        height: 2,
        delay,
        buffer: vec![index; 6].into(),
        ..Default::default()
    }
}

fn patch(left: u16, indices: &[u8], dispose: DisposalMethod, delay: u16) -> Frame<'static> {
    Frame {
        top: 1,
        left,
        width: indices.len() as u16,
        height: 1,
        delay,
        dispose,
        transparent: Some(3),
        buffer: indices.to_vec().into(),
        ..Default::default()
    }
}

// Decode via the independently implemented preview compositor, at source resolution.
fn visible(path: &Path) -> Vec<(Vec<u8>, u32)> {
    crate::ui::preview::decode(path, (3, 2), 4096, &AtomicBool::new(false), |_, _, _| {})
        .unwrap()
        .frames
}

fn png_pixels(path: &Path) -> Vec<u8> {
    let mut reader = png::Decoder::new(BufReader::new(File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    assert_eq!(
        (info.width, info.height, info.color_type),
        (3, 2, png::ColorType::Rgba)
    );
    data
}

#[test]
fn trim_inside_deltas_and_extract_png_use_the_visible_image_at_source_time() {
    let mut local = patch(1, &[0, 3], Previous, 10);
    local.palette = Some(vec![0, 255, 0, 255, 0, 0, 0, 0, 255, 0, 0, 0]);
    let source = Fixture::new(&[
        solid(0, 10),
        local,
        patch(0, &[2, 3], Background, 10),
        patch(2, &[1], Keep, 10),
    ]);
    assert_eq!(
        extract_png(&source.0, 13, &AtomicBool::new(true)).unwrap_err(),
        "cancelled"
    );
    source.assert_only_original();
    let expected = vec![
        ([RED, RED, RED, RED, GREEN, RED].concat(), 7),
        ([RED, RED, RED, BLUE, RED, RED].concat(), 10),
        ([RED, RED, RED, EMPTY, EMPTY, GREEN].concat(), 4),
    ];
    let out = source.edit(EditOptions {
        start_cs: 13,
        end_cs: Some(34),
        ..Default::default()
    });
    assert_eq!(visible(&out), expected);
    for (at, i) in [(10, 0), (19, 0), (20, 1), (39, 2)] {
        let png = extract_png(&source.0, at, &AtomicBool::new(false)).unwrap();
        assert_eq!(png_pixels(&png), expected[i].0);
    }
    assert!(extract_png(&source.0, 40, &AtomicBool::new(false)).is_err());
}

#[test]
fn changing_speed_and_plays_preserves_palette_and_offsets_without_rounding_drift() {
    let mut delta = patch(1, &[2, 3], Keep, 5);
    delta.palette = Some(vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    let source = Fixture::new(&[solid(0, 5), delta.clone(), solid(1, 5)]);
    for (speed, looping, repeat, delays) in [
        (
            Speed::Normal,
            LoopMode::Original,
            Repeat::Finite(4),
            [5, 5, 5],
        ),
        (Speed::Half, LoopMode::Once, Repeat::Finite(0), [10, 10, 10]),
        (
            Speed::OneAndHalf,
            LoopMode::Plays(3),
            Repeat::Finite(2),
            [3, 4, 3],
        ),
        (
            Speed::Double,
            LoopMode::Infinite,
            Repeat::Infinite,
            [3, 2, 3],
        ),
    ] {
        let out = source.edit(EditOptions {
            speed,
            looping,
            ..Default::default()
        });
        let decoder = gif::Decoder::new(File::open(out).unwrap()).unwrap();
        assert_eq!(decoder.repeat(), repeat);
        assert_eq!(decoder.global_palette(), Some(PALETTE));
        let frames: Vec<_> = decoder.into_iter().collect::<Result<_, _>>().unwrap();
        assert_eq!(frames.iter().map(|f| f.delay).collect::<Vec<_>>(), delays);
        let f = &frames[1];
        assert_eq!(
            (f.left, f.top, f.width, f.height, f.transparent),
            (1, 1, 2, 1, Some(3))
        );
        assert_eq!(f.palette, delta.palette);
        assert_eq!(f.buffer, delta.buffer);
    }
}

#[test]
fn coalesces_visually_equal_holds_after_trim_before_speed_and_freeze() {
    let source = Fixture::new(&[
        solid(0, 80),
        patch(0, &[3], Keep, 60),
        solid(1, 50),
        solid(2, 120),
    ]);
    for (inactivity, delays) in [
        (Inactivity::Limit1s, [50, 25, 45]),
        (Inactivity::Limit500ms, [25, 25, 45]),
        (Inactivity::RemoveLong, [5, 25, 45]),
    ] {
        let path = source.edit(EditOptions {
            start_cs: 10,
            end_cs: Some(230),
            inactivity,
            speed: Speed::Double,
            freeze_cs: 25,
            ..Default::default()
        });
        assert_eq!(
            visible(&path)
                .into_iter()
                .map(|(_, d)| d)
                .collect::<Vec<_>>(),
            delays
        );
    }
}

#[test]
fn speeding_past_a_one_tick_disposal_does_not_leave_stale_pixels() {
    let source = Fixture::new(&[
        solid(0, 3),
        patch(0, &[1], Background, 1),
        patch(1, &[2], Keep, 2),
    ]);
    let out = source.edit(EditOptions {
        speed: Speed::Double,
        ..Default::default()
    });
    assert_eq!(
        visible(&out),
        vec![
            ([RED; 6].concat(), 2),
            ([RED, RED, RED, EMPTY, BLUE, RED].concat(), 1)
        ]
    );
}

#[test]
fn long_delays_split_without_disposing_transparent_patches_too_early() {
    let source = Fixture::new(&[
        solid(0, 10),
        patch(1, &[3, 1], Background, u16::MAX),
        patch(0, &[2], Keep, 5),
    ]);
    let out = source.edit(EditOptions {
        speed: Speed::Half,
        freeze_cs: 70_000,
        ..Default::default()
    });
    let frames = visible(&out);
    assert_eq!(frames.iter().map(|f| f.1).sum::<u32>(), 201_100);
    assert_eq!(frames[1].0, [RED, RED, RED, RED, RED, GREEN].concat());
    assert_eq!(frames[1], frames[2]);
    assert_eq!(frames[3].0, [RED, RED, RED, BLUE, EMPTY, EMPTY].concat());
    assert_eq!(frames[3].0, frames[4].0);
}

#[test]
fn publication_skips_collisions_and_does_not_modify_the_source() {
    let source = Fixture::new(&[solid(0, 5)]);
    let original = fs::read(&source.0).unwrap();
    let occupied = source.0.with_file_name("á-edited.gif");
    fs::write(&occupied, b"keep").unwrap();
    fs::create_dir(source.0.with_file_name("á-edited-2.gif")).unwrap();
    let out = source.edit(EditOptions::default());
    assert_eq!(out, source.0.with_file_name("á-edited-3.gif"));
    assert_eq!(fs::read(occupied).unwrap(), b"keep");
    assert_eq!(fs::read(&source.0).unwrap(), original);
    assert_eq!(visible(&out), vec![([RED; 6].concat(), 5)]);
}

#[test]
fn failed_edits_and_cancellation_before_publication_clean_up_the_output() {
    let source = Fixture::new(&[solid(0, 5), solid(1, 5)]);
    let cancel = AtomicBool::new(false);
    for options in [
        EditOptions {
            start_cs: 10,
            ..Default::default()
        },
        EditOptions {
            start_cs: 2,
            end_cs: Some(2),
            ..Default::default()
        },
        EditOptions {
            looping: LoopMode::Plays(0),
            ..Default::default()
        },
        EditOptions {
            freeze_cs: u64::MAX,
            ..Default::default()
        },
    ] {
        assert!(edit(&source.0, &options, &cancel).is_err());
        source.assert_only_original();
    }
    let result = publish(&source.0, "edited", "gif", &cancel, |writer| {
        writer.write_all(b"partial").unwrap();
        cancel.store(true, Ordering::Relaxed);
        Ok(())
    });
    assert_eq!(result.unwrap_err(), "cancelled");
    assert_eq!(
        edit(&source.0, &EditOptions::default(), &cancel).unwrap_err(),
        "cancelled"
    );
    source.assert_only_original();
    cancel.store(false, Ordering::Relaxed);
    let mut truncated = fs::read(&source.0).unwrap();
    truncated.truncate(truncated.len() - 5);
    fs::write(&source.0, truncated).unwrap();
    assert!(edit(&source.0, &EditOptions::default(), &cancel).is_err());
    source.assert_only_original();
}
