//! Size-limited exports of existing GIFs. Every attempt starts from the original.

use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::output::TempGif;

mod frames;

// Bound work even for tiny files containing very large, highly compressed frames.
const MAX_PIXELS: usize = 4096 * 2160;
const MAX_FRAMES: usize = 30_001; // 600 seconds at Grif's highest frame rate
const MAX_INPUT_BYTES: u64 = 4 << 30;

#[derive(Clone, Copy)]
struct Profile {
    percent: usize,
    min_delay: u16,
    levels: u8,
}

// Keep text at native resolution first. Reduce motion before shrinking further.
// Zero levels uses the GIF encoder's full adaptive palette.
const PROFILES: &[Profile] = &[
    Profile {
        percent: 100,
        min_delay: 0,
        levels: 0,
    },
    Profile {
        percent: 100,
        min_delay: 10,
        levels: 0,
    },
    Profile {
        percent: 85,
        min_delay: 12,
        levels: 6,
    },
    Profile {
        percent: 70,
        min_delay: 16,
        levels: 6,
    },
    Profile {
        percent: 55,
        min_delay: 20,
        levels: 5,
    },
    Profile {
        percent: 40,
        min_delay: 25,
        levels: 4,
    },
    Profile {
        percent: 25,
        min_delay: 40,
        levels: 4,
    },
    Profile {
        percent: 15,
        min_delay: 50,
        levels: 3,
    },
];

/// Write a separate adjacent GIF, returning its path only after finalization.
/// Run on a worker thread. A target below the smallest usable attempt is an error.
pub fn optimize(input: &Path, max_bytes: u64, cancel: &AtomicBool) -> Result<PathBuf, String> {
    check_cancel(cancel)?;
    if max_bytes == 0 {
        return Err("Choose a positive GIF size limit.".into());
    }
    let mut source = File::open(input).map_err(io_error)?;
    let meta = source.metadata().map_err(io_error)?;
    if !meta.is_file() || meta.len() > MAX_INPUT_BYTES {
        return Err("Choose a GIF file of at most 4 GiB.".into());
    }
    let (temp, mut output) = TempGif::export(input).map_err(io_error)?;

    if meta.len() <= max_bytes {
        // Validate exactly the bytes being published, including the last frame and trailer.
        let mut reader = Source {
            file: source.take(meta.len()),
            cancel,
        };
        io::copy(&mut reader, &mut output).map_err(io_error)?;
        let copy = File::open(temp.path()).map_err(io_error)?;
        let mut decoder = decoder(&copy, meta.len(), cancel)?;
        let mut count = 0;
        while next_frame(&mut decoder, &mut count, cancel)?.is_some() {}
    } else {
        let mut fits = false;
        for &profile in PROFILES {
            check_cancel(cancel)?;
            source.rewind().map_err(io_error)?;
            output.set_len(0).map_err(io_error)?;
            output.rewind().map_err(io_error)?;
            let mut writer = Limited {
                file: BufWriter::new(&mut output),
                remaining: max_bytes,
                exceeded: false,
            };
            let decoder = decoder(&source, meta.len(), cancel)?;
            let result = frames::encode(decoder, &mut writer, profile, cancel);
            if writer.exceeded {
                continue;
            }
            result?;
            writer.flush().map_err(io_error)?;
            fits = true;
            break;
        }
        if !fits {
            return Err("Could not fit the GIF. Try a larger size limit.".into());
        }
    }
    output.sync_all().map_err(io_error)?;
    let size = output.metadata().map_err(io_error)?.len();
    if size == 0 || size > max_bytes {
        return Err("The optimized GIF is outside the requested size limit.".into());
    }
    drop(output);
    temp.publish_export(input, "optimized", "gif", cancel)
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    Ok(())
}

fn io_error(e: io::Error) -> String {
    e.to_string()
}

struct Source<'a, R> {
    file: io::Take<R>,
    cancel: &'a AtomicBool,
}

impl<R: Read> Read for Source<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        check_cancel(self.cancel).map_err(io::Error::other)?;
        self.file.read(buf)
    }
}

fn decoder<'a>(
    file: &'a File,
    len: u64,
    cancel: &'a AtomicBool,
) -> Result<gif::Decoder<impl Read + 'a>, String> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    options.check_frame_consistency(true);
    // Use the same LZW policy as preview. Strict end-code checking rejects
    // some complete 256-color frames written by gif's own encoder.
    let decoder = options
        .read_info(Source {
            file: file.take(len),
            cancel,
        })
        .map_err(|e| format!("Cannot read GIF: {e}"))?;
    let pixels = usize::from(decoder.width()) * usize::from(decoder.height());
    if pixels == 0 || pixels > MAX_PIXELS {
        return Err("GIF dimensions exceed the optimization limit.".into());
    }
    Ok(decoder)
}

fn next_frame<'a>(
    decoder: &'a mut gif::Decoder<impl Read>,
    count: &mut usize,
    cancel: &AtomicBool,
) -> Result<Option<&'a gif::Frame<'static>>, String> {
    check_cancel(cancel)?;
    let frame = decoder
        .read_next_frame()
        .map_err(|e| format!("Cannot decode GIF: {e}"))?;
    if let Some(frame) = frame {
        *count += 1;
        if *count > MAX_FRAMES || frame.width == 0 || frame.height == 0 {
            return Err("Unsupported GIF frame count or dimensions.".into());
        }
    } else if *count == 0 {
        return Err("The GIF contains no frames.".into());
    }
    Ok(frame)
}

// Stop an unsuccessful attempt as soon as it cannot fit, including headers and trailer.
struct Limited<'a> {
    file: BufWriter<&'a mut File>,
    remaining: u64,
    exceeded: bool,
}

impl Write for Limited<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() as u64 > self.remaining {
            self.exceeded = true;
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let n = self.file.write(buf)?;
        self.remaining -= n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests;
