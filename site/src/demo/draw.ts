export type Context = CanvasRenderingContext2D;
export type Point = readonly [x: number, y: number];
export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

const FONT = '"Inter Variable", "Segoe UI", Arial, sans-serif';

export const clamp = (value: number, low: number, high: number) =>
  Math.max(low, Math.min(high, value));

/** Goes from 0 to 1 and slows down at both ends. */
export const ease = (value: number) => {
  const v = clamp(value, 0, 1);
  return v * v * (3 - 2 * v);
};

export function box(
  g: Context,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number | number[],
  color: string,
) {
  g.beginPath();
  g.roundRect(x, y, w, h, radius);
  g.fillStyle = color;
  g.fill();
}

export function disc(g: Context, x: number, y: number, radius: number, color: string) {
  g.beginPath();
  g.arc(x, y, radius, 0, 7);
  g.fillStyle = color;
  g.fill();
}

export function write(
  g: Context,
  text: string,
  x: number,
  y: number,
  size: number,
  color: string,
  weight = 400,
  align: CanvasTextAlign = "left",
) {
  g.font = `${weight} ${size}px ${FONT}`;
  g.textAlign = align;
  g.textBaseline = "alphabetic";
  g.fillStyle = color;
  g.fillText(text, x, y);
}

/** Runs `paint` with a drop shadow, then takes the shadow away. */
export function shadowed(
  g: Context,
  color: string,
  blur: number,
  offset: number,
  paint: () => void,
) {
  g.save();
  g.shadowColor = color;
  g.shadowBlur = blur;
  g.shadowOffsetY = offset;
  paint();
  g.restore();
}

/** Runs `paint` inside a rounded rectangle, with its corner at 0,0 and its own scale. */
export function inside(g: Context, area: Rect, radius: number, scale: number, paint: () => void) {
  g.save();
  g.beginPath();
  g.roundRect(area.x, area.y, area.w, area.h, radius);
  g.clip();
  g.translate(area.x, area.y);
  g.scale(scale, scale);
  paint();
  g.restore();
}

const ARROW: readonly Point[] = [
  [0, 0],
  [0, 21],
  [5.2, 16.4],
  [8.8, 24.4],
  [12.4, 22.8],
  [8.9, 15],
  [15.6, 14.6],
];

export function arrow(g: Context, x: number, y: number, scale: number) {
  g.save();
  g.translate(x, y);
  g.scale(scale, scale);
  g.beginPath();
  for (const [px, py] of ARROW) g.lineTo(px, py);
  g.closePath();
  g.lineJoin = "round";
  g.lineWidth = 2.6;
  g.strokeStyle = "#fff";
  g.stroke();
  g.fillStyle = "#101010";
  g.fill();
  g.restore();
}
