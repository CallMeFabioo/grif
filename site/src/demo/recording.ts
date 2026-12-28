import type { Rect } from "./draw";
import { HEIGHT, WIDTH } from "./scene";

/** The app stops a recording after this many seconds by default. */
export const MAX_SECONDS = 60;
const SMALLEST = { w: 50, h: 40 };

/** Intervals of the scene's clock. Pausing ends one and Play starts another. */
export class Recording {
  readonly #spans: { from: number; to: number }[] = [];

  /** Starts an interval at this moment of the scene. */
  start(clock: number) {
    this.#spans.push({ from: clock, to: clock });
  }

  /** Extends the current interval, up to the limit. */
  advance(clock: number) {
    const last = this.#spans.at(-1);
    if (!last) return;
    last.to += Math.min(Math.max(0, clock - last.to), MAX_SECONDS - this.duration);
  }

  get duration() {
    return this.#spans.reduce((sum, { from, to }) => sum + to - from, 0);
  }

  get full() {
    return this.duration >= MAX_SECONDS - 1e-6;
  }

  /** The moment of the scene to show after playing for this long. It repeats. */
  at(elapsed: number) {
    const { duration } = this;
    let left = duration > 0 ? elapsed % duration : 0;
    for (const { from, to } of this.#spans) {
      if (left < to - from) return from + left;
      left -= to - from;
    }
    return this.#spans.at(-1)?.to ?? 0;
  }
}

/** The area between two corners, in any direction. */
export const areaBetween = (
  [x0, y0]: readonly [number, number],
  [x1, y1]: readonly [number, number],
): Rect => ({
  x: Math.min(x0, x1),
  y: Math.min(y0, y1),
  w: Math.max(2, Math.abs(x1 - x0)),
  h: Math.max(2, Math.abs(y1 - y0)),
});

export const isLargeEnough = (area: Rect) => area.w >= SMALLEST.w && area.h >= SMALLEST.h;

/** Where the controls go, in pixels: below the area, or inside it if there is no room. */
export function placeBar(area: Rect, stageWidth: number, bar: { w: number; h: number }) {
  const scale = stageWidth / WIDTH;
  const gap = 6;
  const bottom = (area.y + area.h) * scale;
  const lowest = HEIGHT * scale - bar.h;
  // On a phone, the controls may touch the area's edge instead of covering its middle.
  const fits = lowest >= bottom - gap;
  return {
    left: Math.max(gap, Math.min(stageWidth - bar.w - gap, area.x * scale)),
    top: fits ? Math.min(bottom + gap, lowest) : Math.max(gap, bottom - bar.h - gap),
  };
}
