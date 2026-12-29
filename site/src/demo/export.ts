import type { Rect } from "./draw";
import type { Clip } from "./clip";

export function outputSize({ w, h }: Rect) {
  const scale = Math.min(1, 500 / w, 320 / h);
  return { width: Math.round(w * scale), height: Math.round(h * scale) };
}

export async function downloadGif(clip: Clip, filename = "grif.gif") {
  const { area, first, end, speed } = clip;
  const { GIFEncoder, quantize, applyPalette } = await import("gifenc");
  const gif = GIFEncoder();
  const canvas = document.createElement("canvas");
  const { width, height } = outputSize(area);
  canvas.width = width;
  canvas.height = height;
  const g = canvas.getContext("2d", { willReadFrequently: true })!;
  // Share one palette across frames to avoid flicker and repeated quantization.
  let palette;
  for (let i = first; i < end; i++) {
    clip.draw(g, i);
    const { data } = g.getImageData(0, 0, width, height);
    palette ??= quantize(data, 256);
    gif.writeFrame(
      applyPalette(data, palette),
      width,
      height,
      i === first ? { palette, delay: 100 / speed } : { delay: 100 / speed },
    );
    if (i % 3 === 0) await new Promise((resolve) => setTimeout(resolve, 0));
  }
  gif.finish();
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([gif.bytes()], { type: "image/gif" }));
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
}
