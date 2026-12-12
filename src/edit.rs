//! Streaming edits of a single GIF playthrough. Run these blocking operations on a worker.
//! All times are in centiseconds. Like the preview, we treat a zero delay as one tick
//! and restore Background to transparent black.

mod canvas;
mod publish;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use gif::{DisposalMethod, Frame, Repeat};

use crate::encoder::RgbaFrame;
use canvas::Canvas;
use publish::publish;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Speed {
    Half,
    #[default]
    Normal,
    OneAndHalf,
    Double,
}

impl Speed {
    // Round boundaries, not individual delays, to avoid drift on short frames.
    fn scale(self, cs: u64) -> u64 {
        match self {
            Self::Half => cs * 2,
            Self::Normal => cs,
            Self::OneAndHalf => (cs * 2 + 1) / 3,
            Self::Double => cs.div_ceil(2),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopMode {
    #[default]
    Original,
    Infinite,
    Once,
    /// Total plays including the initial play. Zero is invalid.
    Plays(u16),
}

impl LoopMode {
    fn repeat(self, original: Repeat) -> Result<Repeat, String> {
        Ok(match self {
            Self::Original => original,
            Self::Infinite => Repeat::Infinite,
            Self::Once => Repeat::Finite(0),
            Self::Plays(0) => return Err("play count must be positive".into()),
            Self::Plays(n) => Repeat::Finite(n - 1),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Inactivity {
    #[default]
    Original,
    Limit1s,
    Limit500ms,
    /// Shorten each continuous hold longer than 500 ms to 100 ms.
    RemoveLong,
}

impl Inactivity {
    fn shorten(self, cs: u64) -> u64 {
        match self {
            Self::Limit1s => cs.min(100),
            Self::Limit500ms => cs.min(50),
            Self::RemoveLong if cs > 50 => 10,
            _ => cs,
        }
    }
}

/// Defaults preserve the full playthrough, speed, holds and loop count.
/// Trim first, then shorten identical visible images, then change speed and add the freeze.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditOptions {
    /// Inclusive source time.
    pub start_cs: u64,
    /// Exclusive source time, clipped to the end of the GIF. None means through the end.
    pub end_cs: Option<u64>,
    pub speed: Speed,
    pub looping: LoopMode,
    /// Extra output time on the last selected image, unaffected by speed or inactivity.
    pub freeze_cs: u64,
    pub inactivity: Inactivity,
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    Ok(())
}

fn open(input: &Path) -> Result<gif::Decoder<File>, String> {
    let file = File::open(input).map_err(|e| format!("could not open GIF: {e}"))?;
    let mut options = gif::DecodeOptions::new();
    options.check_frame_consistency(true);
    let decoder = options
        .read_info(file)
        .map_err(|e| format!("invalid GIF: {e}"))?;
    // Bound the logical canvas independently of the decoder's per-frame memory limit.
    let pixels = u32::from(decoder.width()) * u32::from(decoder.height());
    if !(1..=7680 * 4320).contains(&pixels) {
        return Err("GIF canvas is empty or exceeds the recording pixel limit".into());
    }
    Ok(decoder)
}

/// Resolve the exact visible source image, including when a reduced preview has
/// coalesced neighboring frames. Abort a seek as soon as the playhead moves again.
pub(crate) fn frame_at(
    input: &Path,
    at_cs: u64,
    cancel: impl Fn() -> bool,
) -> Result<RgbaFrame, String> {
    let decoder = open(input)?;
    let mut canvas = Canvas::new(&decoder);
    let mut end = 0u64;
    for frame in decoder {
        if cancel() {
            return Err("cancelled".into());
        }
        let frame = frame.map_err(|e| format!("could not decode GIF: {e}"))?;
        canvas.draw(&frame)?;
        end += u64::from(frame.delay.max(1));
        if at_cs < end {
            return Ok(RgbaFrame {
                width: canvas.width.into(),
                height: canvas.height.into(),
                data: canvas.pixels,
            });
        }
    }
    Err("frame time is outside the GIF".into())
}

/// Save the composition visible at exactly `at_cs` as an original-resolution PNG.
pub fn extract_png(input: &Path, at_cs: u64, cancel: &AtomicBool) -> Result<PathBuf, String> {
    check_cancel(cancel)?;
    let frame = frame_at(input, at_cs, || cancel.load(Ordering::Relaxed))?;
    check_cancel(cancel)?;
    publish(input, "frame", "png", cancel, |out| {
        let mut enc = png::Encoder::new(out, frame.width, frame.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer
            .write_image_data(&frame.data)
            .map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())
    })
}

/// Write a new adjacent GIF without replacing the source or existing edits. Cancellation
/// is checked between frames, during long holds, and immediately before publication.
pub fn edit(input: &Path, options: &EditOptions, cancel: &AtomicBool) -> Result<PathBuf, String> {
    check_cancel(cancel)?;
    let end = options.end_cs.unwrap_or(u64::MAX);
    if options.start_cs >= end {
        return Err("select a non-empty time range".into());
    }
    let decoder = open(input)?;
    let repeat = options.looping.repeat(decoder.repeat())?;
    let mut canvas = Canvas::new(&decoder);
    publish(input, "edited", "gif", cancel, |out| {
        let mut encoder = gif::Encoder::new(out, canvas.width, canvas.height, &canvas.global)
            .map_err(|e| e.to_string())?;
        encoder.set_repeat(repeat).map_err(|e| e.to_string())?;
        let mut editor = Editor::new(options);
        let mut start = 0;
        for frame in decoder {
            check_cancel(cancel)?;
            let frame = frame.map_err(|e| format!("could not decode GIF: {e}"))?;
            let next = start + u64::from(frame.delay.max(1));
            let duration = next.min(end).saturating_sub(start.max(options.start_cs));
            canvas.draw(&frame)?;
            if duration > 0 {
                editor.push(&mut encoder, &canvas, frame, duration, cancel)?;
            } else {
                editor.rebuild = true;
            }
            if next >= end {
                break;
            }
            start = next;
        }
        editor.finish(&mut encoder, cancel)?;
        encoder.into_inner().map_err(|e| e.to_string())?;
        Ok(())
    })
}

// One pending hold lets us add a freeze even when the last frame isn't known in advance.
struct Hold {
    frame: Frame<'static>,
    duration: u64,
    pixels: Vec<u8>,
}

impl Hold {
    /// Reset the output canvas before writing a new full image. A partial Background
    /// rectangle would leave old opaque pixels behind newly transparent ones.
    fn clear_after(&mut self, canvas: &Canvas) {
        if !covers_canvas(&self.frame, canvas) {
            self.frame = Frame::from_rgba_speed(canvas.width, canvas.height, &mut self.pixels, 10);
        }
        self.frame.dispose = DisposalMethod::Background;
    }
}

struct Editor<'a> {
    options: &'a EditOptions,
    pending: Option<Hold>,
    // Elapsed source time after shortening pauses, before changing speed.
    elapsed: u64,
    // True when the next delta can't use the original underlying image.
    rebuild: bool,
}

impl<'a> Editor<'a> {
    fn new(options: &'a EditOptions) -> Self {
        Self {
            options,
            pending: None,
            elapsed: 0,
            rebuild: false,
        }
    }

    fn push(
        &mut self,
        encoder: &mut gif::Encoder<impl Write>,
        canvas: &Canvas,
        frame: Frame<'static>,
        duration: u64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let options = self.options;
        if let Some(mut prev) = self.pending.take() {
            if options.inactivity != Inactivity::Original && prev.pixels == canvas.pixels {
                prev.duration += duration;
                // Equal displayed pixels can still leave different post-disposal canvases.
                if transient(&prev.frame) || transient(&frame) {
                    prev.clear_after(canvas);
                    self.rebuild = true;
                }
                self.pending = Some(prev);
                return Ok(());
            }
            let delay = self.advance(prev.duration)?;
            let speed = options.speed;
            if delay == 0 {
                // A one-tick source image can disappear when rounding at higher speeds.
                self.rebuild = true;
            } else {
                if speed.scale(self.elapsed + duration) == speed.scale(self.elapsed) {
                    // Clear the entire image before a skipped frame. Its disposal might
                    // otherwise leave stale opaque pixels under the following delta.
                    prev.clear_after(canvas);
                    self.rebuild = true;
                }
                write_hold(encoder, prev.frame, delay, cancel)?;
            }
        }

        // Keep the source color table and indices whenever the delta still has its base.
        let mut output = frame;
        if self.rebuild {
            self.rebuild = transient(&output);
            if !covers_canvas(&output, canvas) || output.transparent.is_some() {
                output = canvas.full_frame();
            }
            output.dispose = if self.rebuild {
                DisposalMethod::Background
            } else {
                DisposalMethod::Keep
            };
        }
        let save_pixels = options.inactivity != Inactivity::Original
            || (!covers_canvas(&output, canvas)
                && matches!(options.speed, Speed::OneAndHalf | Speed::Double));
        self.pending = Some(Hold {
            frame: output,
            duration,
            pixels: if save_pixels {
                canvas.pixels.clone()
            } else {
                Vec::new()
            },
        });
        Ok(())
    }

    fn advance(&mut self, duration: u64) -> Result<u64, String> {
        let start = self.options.speed.scale(self.elapsed);
        self.elapsed += self.options.inactivity.shorten(duration);
        let end = self.options.speed.scale(self.elapsed);
        // The preview carries total centiseconds as a u32. Also reject excessive freezes
        // before splitting them into GIF frames.
        if end.saturating_add(self.options.freeze_cs) > u64::from(u32::MAX) {
            return Err("edited GIF duration exceeds the preview limit".into());
        }
        Ok(end - start)
    }

    fn finish(
        &mut self,
        encoder: &mut gif::Encoder<impl Write>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let last = self
            .pending
            .take()
            .ok_or("selected range contains no frames")?;
        let delay = self.advance(last.duration)? + self.options.freeze_cs;
        write_hold(encoder, last.frame, delay, cancel)
    }
}

fn covers_canvas(frame: &Frame<'_>, canvas: &Canvas) -> bool {
    frame.width == canvas.width && frame.height == canvas.height
}

fn transient(frame: &Frame<'_>) -> bool {
    matches!(
        frame.dispose,
        DisposalMethod::Previous | DisposalMethod::Background
    )
}

fn write_hold(
    encoder: &mut gif::Encoder<impl Write>,
    mut frame: Frame<'_>,
    mut delay: u64,
    cancel: &AtomicBool,
) -> Result<(), String> {
    // Repeating Previous restores the same base between chunks. Background must only
    // clear the rectangle after the final chunk, especially when the patch has holes.
    let disposal = frame.dispose;
    while delay > 0 {
        check_cancel(cancel)?;
        let max = u64::from(u16::MAX);
        // Avoid leaving a one-tick tail that browsers may stretch to 100 ms.
        let chunk = if delay == max + 1 {
            max - 1
        } else {
            delay.min(max)
        };
        delay -= chunk;
        frame.delay = chunk as u16;
        frame.dispose = if delay > 0 && disposal == DisposalMethod::Background {
            DisposalMethod::Keep
        } else {
            disposal
        };
        encoder.write_frame(&frame).map_err(|e| e.to_string())?;
        if delay > 0 && !transient(&frame) && disposal != DisposalMethod::Background {
            // Further chunks only hold the already visible image.
            frame = Frame {
                width: 1,
                height: 1,
                palette: Some(vec![0; 6]),
                transparent: Some(0),
                buffer: std::borrow::Cow::Borrowed(&[0]),
                ..Frame::default()
            };
        }
    }
    Ok(())
}
