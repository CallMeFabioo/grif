import type { Rect } from "./draw";
import type { Recording } from "./recording";
import { drawCrop } from "./scene";

export function outputSize({ w, h }: Rect) {
  const scale = Math.min(1, 500 / w, 320 / h);
  return { width: Math.round(w * scale), height: Math.round(h * scale) };
}

export async function downloadGif(area: Rect, recording: Recording, speed: number) {
  const { GIFEncoder, quantize, applyPalette } = await import("gifenc");
  const gif = GIFEncoder();
  const canvas = document.createElement("canvas");
  const { width, height } = outputSize(area);
  canvas.width = width;
  canvas.height = height;
  const g = canvas.getContext("2d", { willReadFrequently: true })!;
  const frames = Math.max(1, Math.round(recording.duration * 10));
  // Share one palette across frames to avoid flicker and repeated quantization.
  let palette;
  for (let i = 0; i < frames; i++) {
    drawCrop(g, area, recording.at((i * recording.duration) / frames));
    const { data } = g.getImageData(0, 0, width, height);
    palette ??= quantize(data, 256);
    gif.writeFrame(
      applyPalette(data, palette),
      width,
      height,
      i === 0 ? { palette, delay: 100 / speed } : { delay: 100 / speed },
    );
    if (i % 3 === 0) await new Promise((resolve) => setTimeout(resolve, 0));
  }
  gif.finish();
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([gif.bytes()], { type: "image/gif" }));
  link.download = "grif.gif";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
}
