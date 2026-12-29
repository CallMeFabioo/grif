const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
const PALETTE = [
  [249, 247, 240],
  [237, 232, 251],
  [227, 219, 249],
  [213, 202, 245],
  [202, 187, 242],
  [184, 166, 237],
];

/**
 * Fills the canvas with a gradient of few colors and an ordered dither, like
 * the palette of a GIF. `value` gives 0 to 1 for a place from 0,0 to 1,1.
 */
function dither(
  canvas: HTMLCanvasElement,
  width: number,
  height: number,
  value: (x: number, y: number) => number,
) {
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  const g = canvas.getContext("2d");
  if (!g || !width || !height) return;
  const image = g.createImageData(width, height);
  for (let y = 0, i = 0; y < height; y++) {
    for (let x = 0; x < width; x++, i += 4) {
      const v = Math.max(0, Math.min(0.999, value(x / width, y / height))) * (PALETTE.length - 1);
      const step = Math.floor(v);
      const limit = ((BAYER[(y & 3) * 4 + (x & 3)] ?? 0) + 0.5) / 16;
      const color = PALETTE[v - step > limit ? step + 1 : step];
      if (color) image.data.set(color, i);
      image.data[i + 3] = 255;
    }
  }
  g.putImageData(image, 0, 0);
}

/** The colors behind the recordings of a group. `seed` varies them. */
export function groupField(canvas: HTMLCanvasElement, time: number, seed: number) {
  dither(
    canvas,
    124,
    96,
    (x, y) =>
      0.52 +
      0.42 * Math.sin(x * 2.6 + seed * 1.7 + time * 0.22) * Math.cos(y * 2.2 - time * 0.16 + seed),
  );
}
