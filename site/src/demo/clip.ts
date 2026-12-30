import { clamp, type Context, type Rect, type Point } from "./draw";
import { Recording } from "./recording";
import { drawScene, TRAM } from "./scene";

import type { Sky } from "./journey";

export interface Effects extends Sky {
  zoom: boolean;
  halo: boolean;
  mask?: Rect;
}
export type Cursor = { time: number; point: Point };

export function renderArea(g: Context, area: Rect, time: number, effects: Effects, point?: Point) {
  const { x, y, w, h } = area;
  const px = clamp(point?.[0] ?? x + w / 2, x, x + w);
  const py = clamp(point?.[1] ?? y + h / 2, y, y + h);
  g.save();
  g.beginPath();
  g.rect(x, y, w, h);
  g.clip();
  g.save();
  if (effects.zoom) {
    g.translate(px, py);
    g.scale(1.75, 1.75);
    g.translate(-px, -py);
  }
  drawScene(g, time, effects);
  g.restore();
  if (effects.mask) {
    const mask = effects.mask;
    g.fillStyle = "#101937";
    g.fillRect(mask.x, mask.y, mask.w, mask.h);
  }
  if (effects.halo) {
    g.translate(px, py);
    g.fillStyle = "rgba(255,221,69,.65)";
    g.beginPath();
    g.arc(0, 0, 25, 0, Math.PI * 2);
    g.fill();
    g.fillStyle = "#111827";
    g.strokeStyle = "#fff";
    g.lineWidth = 2;
    g.beginPath();
    g.moveTo(0, 0);
    g.lineTo(2, 22);
    g.lineTo(8, 16);
    g.lineTo(17, 15);
    g.closePath();
    g.fill();
    g.stroke();
  }
  g.restore();
}

/** The original intervals stay intact. Edits refer to a half-open range of 10 fps frames. */
export class Clip {
  readonly frames: number;
  first = 0;
  end: number;
  speed = 1;
  constructor(
    readonly area: Rect,
    readonly recording: Recording,
    readonly effects: Effects = { theme: 0, zoom: false, halo: false },
    readonly path: Cursor[] = [],
  ) {
    this.frames = Math.max(1, Math.round(recording.duration * 10));
    this.end = this.frames;
  }

  get duration() {
    return (this.end - this.first) / 10 / this.speed;
  }
  frameAt(seconds: number) {
    return this.first + (Math.floor(seconds * 10 * this.speed) % (this.end - this.first));
  }

  paint(g: Context, frame: number) {
    const t = this.recording.at((frame * this.recording.duration) / this.frames);
    const point = this.path.findLast((sample) => sample.time <= t)?.point;
    renderArea(g, this.area, t, this.effects, point);
  }

  draw(g: Context, frame: number) {
    const { x, y, w, h } = this.area;
    const sx = g.canvas.width / w,
      sy = g.canvas.height / h;
    g.setTransform(sx, 0, 0, sy, -x * sx, -y * sy);
    this.paint(g, frame);
  }
}

export function example() {
  const recording = new Recording();
  recording.start(0);
  recording.advance(4);
  return new Clip(TRAM, recording);
}
