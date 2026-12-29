export type Context = CanvasRenderingContext2D;
export type Point = readonly [x: number, y: number];
export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export const clamp = (value: number, low: number, high: number) =>
  Math.max(low, Math.min(high, value));
