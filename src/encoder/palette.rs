//! `gif::Frame::from_rgba_speed` with identical output (gif 0.14.2), without a
//! tree insertion, a tree lookup or a NeuQuant search for every pixel.

use std::borrow::Cow;

type Pixel = [u8; 4];

/// A local palette holds this many colors; one more switches to NeuQuant.
const MAX_COLORS: usize = 256;
/// Four slots per color keep the exact palette's probes short.
const SLOT_BITS: u32 = 10;
/// Size of the NeuQuant memo: 16K colors.
const CACHE_BITS: u32 = 14;

/// Like the original, leaves `pixels` with binary alpha and a single
/// transparent color.
pub(super) fn from_rgba(
    width: u16,
    height: u16,
    pixels: &mut [u8],
    speed: i32,
) -> gif::Frame<'static> {
    assert_eq!(
        usize::from(width) * usize::from(height) * 4,
        pixels.len(),
        "pixel data does not match the frame size"
    );
    assert!((1..=30).contains(&speed), "speed must be in 1..=30");

    let transparent = normalize(pixels);
    let colors = pixels.as_chunks::<4>().0;
    let mut buffer = Vec::with_capacity(colors.len());
    let (palette, transparent) = match exact(colors, &mut buffer) {
        Some(sorted) => (
            sorted.iter().flat_map(|&[r, g, b, _]| [r, g, b]).collect(),
            transparent.map(|color| position(&sorted, color)),
        ),
        None => {
            buffer.clear();
            let nq = color_quant::NeuQuant::new(speed, MAX_COLORS, pixels);
            neuquant(&nq, colors, &mut buffer);
            (
                nq.color_map_rgb(),
                transparent.map(|color| nq.index_of(&color) as u8),
            )
        }
    };
    gif::Frame {
        width,
        height,
        buffer: Cow::Owned(buffer),
        palette: Some(palette),
        transparent,
        ..gif::Frame::default()
    }
}

/// Makes visible pixels opaque and gives every transparent one the value of the
/// first, which is returned.
fn normalize(pixels: &mut [u8]) -> Option<Pixel> {
    let mut transparent = None;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        if pixel[3] != 0 {
            pixel[3] = 255;
        } else {
            *pixel = *transparent.get_or_insert(*pixel);
        }
    }
    transparent
}

/// Indexes an image of at most 256 colors into `buffer` and returns its
/// palette, sorted by RGBA value. Stops at the 257th color.
fn exact(colors: &[Pixel], buffer: &mut Vec<u8>) -> Option<Vec<Pixel>> {
    let mut table = ColorTable::new();
    index_runs(colors, buffer, |color| table.insert(color))?;

    // The table numbers colors as they appear; renumber them in sorted order.
    let found = &table.colors[..table.len];
    let mut sorted = found.to_vec();
    sorted.sort_unstable();
    let mut rank = [0; MAX_COLORS];
    for (rank, &color) in rank.iter_mut().zip(found) {
        *rank = position(&sorted, color);
    }
    for index in buffer {
        *index = rank[usize::from(*index)];
    }
    Some(sorted)
}

fn position(sorted: &[Pixel], color: Pixel) -> u8 {
    sorted
        .binary_search(&color)
        .expect("color taken from the image") as u8
}

/// Indexes `colors` into `buffer` with the trained network. `index_of` searches
/// the palette, so remember its answers in a direct-mapped cache.
fn neuquant(nq: &color_quant::NeuQuant, colors: &[Pixel], buffer: &mut Vec<u8>) {
    // An entry is empty or names the color it answers for.
    let mut cache: Vec<Option<(Pixel, u8)>> = vec![None; 1 << CACHE_BITS];
    index_runs(colors, buffer, |color| {
        let entry = &mut cache[hash(color, CACHE_BITS)];
        Some(match *entry {
            Some((cached, index)) if cached == color => index,
            _ => {
                let index = nq.index_of(&color) as u8;
                *entry = Some((color, index));
                index
            }
        })
    });
}

/// Appends the index of every color, asking `index_of` only when the color
/// changes: screen content comes in runs. Stops if `index_of` gives up.
fn index_runs(
    colors: &[Pixel],
    buffer: &mut Vec<u8>,
    mut index_of: impl FnMut(Pixel) -> Option<u8>,
) -> Option<()> {
    let mut last = None;
    for &color in colors {
        let index = match last {
            Some((previous, index)) if previous == color => index,
            _ => index_of(color)?,
        };
        last = Some((color, index));
        buffer.push(index);
    }
    Some(())
}

fn hash(color: Pixel, bits: u32) -> usize {
    (u32::from_le_bytes(color).wrapping_mul(0x9E37_79B1) >> (32 - bits)) as usize
}

/// Up to 256 colors in an open-addressing table on the stack.
struct ColorTable {
    /// Zero is empty, otherwise one plus the color's position in `colors`.
    slots: [u16; 1 << SLOT_BITS],
    colors: [Pixel; MAX_COLORS],
    len: usize,
}

impl ColorTable {
    fn new() -> Self {
        Self {
            slots: [0; 1 << SLOT_BITS],
            colors: [[0; 4]; MAX_COLORS],
            len: 0,
        }
    }

    /// The color's number in order of appearance; `None` for a 257th color.
    fn insert(&mut self, color: Pixel) -> Option<u8> {
        let mut slot = hash(color, SLOT_BITS);
        loop {
            match usize::from(self.slots[slot]) {
                0 => break,
                n if self.colors[n - 1] == color => return Some((n - 1) as u8),
                _ => slot = (slot + 1) % self.slots.len(),
            }
        }
        let index = self.len;
        *self.colors.get_mut(index)? = color;
        self.len += 1;
        self.slots[slot] = self.len as u16;
        Some(index as u8)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// Runs both implementations on copies of `pixels` and compares everything
    /// they produce. `gif` is the oracle.
    fn check(width: u16, height: u16, pixels: &[Pixel], speed: i32) -> gif::Frame<'static> {
        let mut expected_pixels = pixels.as_flattened().to_vec();
        let mut actual_pixels = expected_pixels.clone();
        let expected =
            gif::Frame::from_rgba_speed(width, height, expected_pixels.as_mut_slice(), speed);
        let actual = from_rgba(width, height, &mut actual_pixels, speed);
        assert!(actual_pixels == expected_pixels, "normalized pixels differ");

        // Destructured so that a new field cannot go uncompared.
        let gif::Frame {
            delay,
            dispose,
            transparent,
            needs_user_input,
            top,
            left,
            width,
            height,
            interlaced,
            palette,
            buffer,
        } = &actual;
        assert_eq!(*delay, expected.delay);
        assert_eq!(*dispose, expected.dispose);
        assert_eq!(*transparent, expected.transparent);
        assert_eq!(*needs_user_input, expected.needs_user_input);
        assert_eq!((*top, *left), (expected.top, expected.left));
        assert_eq!((*width, *height), (expected.width, expected.height));
        assert_eq!(*interlaced, expected.interlaced);
        assert_eq!(*palette, expected.palette);
        assert!(*buffer == expected.buffer, "index buffers differ");
        actual
    }

    fn check_row(pixels: &[Pixel], speed: i32) -> gif::Frame<'static> {
        check(u16::try_from(pixels.len()).unwrap(), 1, pixels, speed)
    }

    /// Distinct colors after normalization.
    fn distinct(pixels: &[Pixel]) -> usize {
        let mut bytes = pixels.as_flattened().to_vec();
        normalize(&mut bytes);
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .collect::<HashSet<_>>()
            .len()
    }

    /// The `i`th of many different opaque colors, not in sorted order.
    fn color(i: usize) -> Pixel {
        let [r, g, b, _] = (i as u32).wrapping_mul(0x0061_C88F).to_le_bytes();
        [r, g, b, 255]
    }

    /// `count` colors, each appearing alone, in runs and again later.
    fn image(count: usize) -> Vec<Pixel> {
        let mut pixels: Vec<Pixel> = (0..count).map(color).collect();
        pixels.extend((0..count).rev().flat_map(|i| [color(i); 3]));
        pixels.extend((0..count * 2).map(|i| color(i * 7 % count)));
        pixels
    }

    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            // xorshift64*
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn below(&mut self, limit: usize) -> usize {
            (self.next() % limit as u64) as usize
        }
    }

    #[test]
    fn one_color() {
        let frame = check(8, 4, &[[10, 20, 30, 255]; 32], 10);
        assert_eq!(frame.palette.unwrap(), [10, 20, 30]);
        check(8, 4, &[[10, 20, 30, 0]; 32], 10);
    }

    #[test]
    fn single_pixel() {
        for pixel in [
            [0, 0, 0, 0],
            [0, 0, 0, 255],
            [9, 8, 7, 0],
            [9, 8, 7, 1],
            [255; 4],
        ] {
            check(1, 1, &[pixel], 1);
        }
    }

    #[test]
    fn empty_frame() {
        check(0, 0, &[], 10);
    }

    #[test]
    fn around_the_palette_limit() {
        for count in [255, 256, 257] {
            let opaque = image(count);
            assert_eq!(distinct(&opaque), count);
            // The transparent color counts toward the limit.
            let mut holes = image(count - 1);
            for i in (0..holes.len()).step_by(5) {
                holes.insert(i, [1, 2, 3, 0]);
            }
            assert_eq!(distinct(&holes), count);
            for pixels in [opaque, holes] {
                for speed in [1, 10, 30] {
                    let frame = check_row(&pixels, speed);
                    let colors = frame.palette.unwrap().len() / 3;
                    assert_eq!(colors, count.min(MAX_COLORS));
                }
            }
        }
    }

    #[test]
    fn the_257th_color_arrives_last() {
        let mut pixels = image(256);
        pixels.push(color(256));
        assert_eq!(distinct(&pixels), 257);
        check_row(&pixels, 10);
    }

    #[test]
    fn hidden_rgb_of_transparent_pixels_is_unified() {
        for count in [20, 600] {
            let mut pixels = image(count);
            for (n, i) in (3..pixels.len()).step_by(4).enumerate() {
                pixels[i] = [n as u8, 200, (n / 3) as u8, 0];
            }
            check_row(&pixels, 10);
        }
    }

    #[test]
    fn partial_alpha_becomes_opaque() {
        for count in [40, 900] {
            let mut pixels = image(count);
            for (i, pixel) in pixels.iter_mut().enumerate() {
                pixel[3] = (i % 254 + 1) as u8;
            }
            check_row(&pixels, 10);
        }
    }

    #[test]
    fn transparent_holes_above_the_palette_limit() {
        // Transparent black is the value most likely to pass for an empty entry.
        for hole in [[0, 0, 0, 0], [255, 255, 255, 0], [12, 34, 56, 0]] {
            let mut pixels = image(1000);
            for i in (0..pixels.len()).step_by(3) {
                pixels[i] = hole;
            }
            // Opaque black next to the holes.
            pixels[1] = [0, 0, 0, 255];
            for speed in [1, 10, 30] {
                assert!(check_row(&pixels, speed).transparent.is_some());
            }
        }
    }

    #[test]
    fn transparent_black_appears_late() {
        let mut pixels = image(1000);
        pixels.push([0; 4]);
        check_row(&pixels, 10);
    }

    /// Different colors whose hash for a table of `bits` is `slot`.
    fn colliding(bits: u32, slot: usize, count: usize) -> Vec<Pixel> {
        (0..u32::MAX)
            .map(|i| {
                let [r, g, b, _] = i.to_le_bytes();
                [r, g, b, 255]
            })
            .filter(|&c| hash(c, bits) == slot)
            .take(count)
            .collect()
    }

    #[test]
    fn colliding_colors_in_the_exact_palette() {
        // The last slot, so that probing also wraps around.
        let same = colliding(SLOT_BITS, (1 << SLOT_BITS) - 1, 257);
        for count in [200, 256, 257] {
            let pixels: Vec<Pixel> = (0..count * 3).map(|i| same[i * 11 % count]).collect();
            assert_eq!(distinct(&pixels), count);
            check_row(&pixels, 10);
        }
    }

    #[test]
    fn colliding_colors_in_the_neuquant_cache() {
        // Few slots and many colors: entries keep evicting one another.
        let mut same = Vec::new();
        for slot in [0, 1, (1 << CACHE_BITS) - 1] {
            same.extend(colliding(CACHE_BITS, slot, 120));
        }
        let mut random = Random(1);
        let mut pixels = same.clone();
        pixels.extend((0..4000).map(|_| same[random.below(same.len())]));
        for i in (0..pixels.len()).step_by(13) {
            pixels[i] = [0; 4];
        }
        for speed in [1, 10] {
            check_row(&pixels, speed);
        }
    }

    #[test]
    fn more_colors_than_cache_entries() {
        let pixels: Vec<Pixel> = (0..200 * 200).map(color).collect();
        assert!(distinct(&pixels) > 1 << CACHE_BITS);
        check(200, 200, &pixels, 10);
    }

    #[test]
    fn random_images() {
        for seed in 1..=60 {
            let mut random = Random(seed);
            let (width, height) = (random.below(90) + 1, random.below(60) + 1);
            // Small palettes, ones around the limit and full noise.
            let colors = [2, 17, 250, 300, 5000, 1 << 24][random.below(6)];
            let run = random.below(6) + 1;
            let alpha = random.below(3);
            let mut current = [0; 4];
            let pixels: Vec<Pixel> = (0..width * height)
                .map(|i| {
                    if i % run == 0 {
                        current = color(random.below(colors));
                        current[3] = match (alpha, random.below(8)) {
                            (0, _) => 255,
                            (_, 0) => 0,
                            (2, 1) => random.next() as u8,
                            _ => 255,
                        };
                    }
                    current
                })
                .collect();
            let speed = [1, 2, 7, 10, 20, 30][random.below(6)];
            check(width as u16, height as u16, &pixels, speed);
        }
    }
}
