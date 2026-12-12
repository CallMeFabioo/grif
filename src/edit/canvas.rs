//! Indexed GIF composition. The decoder checks rectangle bounds and deinterlaces rows.

use std::fs::File;

use gif::{DisposalMethod, Frame};

struct Disposal {
    start: usize,
    row_len: usize,
    rows: usize,
    restore: bool,
}

pub(super) struct Canvas {
    pub width: u16,
    pub height: u16,
    pub global: Vec<u8>,
    pub pixels: Vec<u8>,
    saved: Vec<u8>,
    pending: Option<Disposal>,
}

impl Canvas {
    pub fn new(decoder: &gif::Decoder<File>) -> Self {
        let (width, height) = (decoder.width(), decoder.height());
        Self {
            width,
            height,
            global: decoder.global_palette().unwrap_or_default().to_vec(),
            pixels: vec![0; usize::from(width) * usize::from(height) * 4],
            saved: Vec::new(),
            pending: None,
        }
    }

    pub fn draw(&mut self, frame: &Frame<'_>) -> Result<(), String> {
        if frame.width == 0 || frame.height == 0 {
            return Err("GIF contains an empty frame".into());
        }
        self.dispose();
        let palette = frame.palette.as_deref().unwrap_or(&self.global);
        let width = usize::from(frame.width);
        let stride = usize::from(self.width) * 4;
        let origin = usize::from(frame.top) * stride + usize::from(frame.left) * 4;
        self.saved.clear();
        if super::transient(frame) {
            self.pending = Some(Disposal {
                start: origin,
                row_len: width * 4,
                rows: usize::from(frame.height),
                restore: frame.dispose == DisposalMethod::Previous,
            });
        }
        for (y, row) in frame.buffer.chunks_exact(width).enumerate() {
            let start = origin + y * stride;
            let dest = &mut self.pixels[start..start + width * 4];
            if frame.dispose == DisposalMethod::Previous {
                self.saved.extend_from_slice(dest);
            }
            for (&idx, pixel) in row.iter().zip(dest.as_chunks_mut::<4>().0) {
                if Some(idx) != frame.transparent {
                    let i = usize::from(idx) * 3;
                    let rgb = palette.get(i..i + 3).ok_or("invalid GIF color index")?;
                    pixel[..3].copy_from_slice(rgb);
                    pixel[3] = 255;
                }
            }
        }
        Ok(())
    }

    fn dispose(&mut self) {
        let Some(rect) = self.pending.take() else {
            return;
        };
        let len = rect.row_len;
        for y in 0..rect.rows {
            let start = rect.start + y * usize::from(self.width) * 4;
            let dest = &mut self.pixels[start..start + len];
            if rect.restore {
                dest.copy_from_slice(&self.saved[y * len..(y + 1) * len]);
            } else {
                dest.fill(0);
            }
        }
    }

    pub fn full_frame(&self) -> Frame<'static> {
        Frame::from_rgba_speed(self.width, self.height, &mut self.pixels.clone(), 10)
    }
}
