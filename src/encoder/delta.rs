//! Retain only the last source frame that made it through the queue. Compare
//! before quantization so palette error never turns into apparent motion.

type Pixel = [u8; 4];

pub(super) fn encode(
    width: u16,
    height: u16,
    current: &[u8],
    previous: Option<&[u8]>,
    speed: i32,
) -> gif::Frame<'static> {
    if let Some(previous) = previous {
        let stride = usize::from(width);
        let old = previous.as_chunks::<4>().0;
        let new = current.as_chunks::<4>().0;
        let Some(rect) = changes(stride, old, new) else {
            // Coalescing can take us back to the last encoded image. Preserve
            // the new delay without repainting an already quantized pixel.
            return gif::Frame::from_palette_pixels(1, 1, [0], [0, 0, 0], Some(0));
        };

        // Pack the changed rectangle. Transparent holes keep static text and
        // gradients stable.
        let mut packed: Vec<Pixel> =
            Vec::with_capacity((rect.right - rect.left) * (rect.bottom - rect.top));
        for y in rect.top..rect.bottom {
            let row = y * stride + rect.left..y * stride + rect.right;
            packed.extend(
                old[row.clone()]
                    .iter()
                    .zip(&new[row])
                    .map(|(old, &new)| if *old == new { [0; 4] } else { new }),
            );
        }
        let pixels = packed.as_flattened_mut();
        let mut patch = quantize(
            (rect.right - rect.left) as u16,
            (rect.bottom - rect.top) as u16,
            pixels,
            speed,
        );
        // NeuQuant can assign an opaque pixel the transparent index. An
        // opaque replacement is required in that case to avoid ghost trails.
        let collision = patch.transparent.is_some_and(|index| {
            patch
                .buffer
                .iter()
                .zip(pixels.as_chunks::<4>().0)
                .any(|(&i, px)| i == index && px[3] != 0)
        });
        if !collision {
            patch.left = rect.left as u16;
            patch.top = rect.top as u16;
            return patch;
        }
    }
    // A complete, opaque first image also clears the final image on repeat.
    // `current` stays untouched: the next frame is compared with it.
    quantize(width, height, &mut current.to_vec(), speed)
}

struct Rect {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

fn changes(stride: usize, old: &[Pixel], new: &[Pixel]) -> Option<Rect> {
    let mut rect = Rect {
        left: stride,
        top: old.len() / stride,
        right: 0,
        bottom: 0,
    };
    for (y, (a, b)) in old
        .chunks_exact(stride)
        .zip(new.chunks_exact(stride))
        .enumerate()
    {
        if a == b {
            continue;
        }
        let mut pairs = a.iter().zip(b);
        let left = pairs.clone().position(|(a, b)| a != b).unwrap();
        let right = pairs.rposition(|(a, b)| a != b).unwrap() + 1;
        rect.left = rect.left.min(left);
        rect.right = rect.right.max(right);
        rect.top = rect.top.min(y);
        rect.bottom = y + 1;
    }
    (rect.bottom > 0).then_some(rect)
}

fn quantize(width: u16, height: u16, pixels: &mut [u8], speed: i32) -> gif::Frame<'static> {
    let mut f = super::palette::from_rgba(width, height, pixels, speed);
    let palette = f.palette.as_mut().unwrap();
    if palette.len() == 256 * 3 {
        // For fixed indices, the rounded mean minimizes squared RGB error.
        // This leaves exact colors and LZW data intact and needs no new image.
        let mut sums = [[0u64; 4]; 256];
        for (&i, px) in f.buffer.iter().zip(pixels.as_chunks::<4>().0) {
            let sum = &mut sums[usize::from(i)];
            for c in 0..3 {
                sum[c] += u64::from(px[c]);
            }
            sum[3] += 1;
        }
        for (color, sum) in palette.as_chunks_mut::<3>().0.iter_mut().zip(sums) {
            let count = sum[3];
            for c in 0..3 {
                if let Some(mean) = (sum[c] + count / 2).checked_div(count) {
                    color[c] = mean as u8;
                }
            }
        }
    }
    f
}
