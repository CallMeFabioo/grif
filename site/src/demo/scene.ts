import type { SceneText } from "../i18n/types";
import {
  arrow,
  box,
  disc,
  ease,
  shadowed,
  write,
  type Context,
  type Point,
  type Rect,
} from "./draw";

export const WIDTH = 720;
export const HEIGHT = 480;
/** Seconds until the scene repeats. */
const LOOP = 6;
/** The shop window, the area that the page starts with. */
export const SHOP: Rect = { x: 40, y: 40, w: 400, h: 312 };
const CHAT: Rect = { x: 468, y: 96, w: 216, h: 236 };
/** When and where the pointer clicks. */
const CLICK = { time: 1.6, x: 300, y: 300 };

/** The colors of the outline and of the light in the app's controls. */
export const PHASE_COLORS = { ready: "#ffbf58", recording: "#f67c7c", paused: "#bec3cd" };

interface Stop {
  time: number;
  at: Point;
}

const START: Stop = { time: 0, at: [596, 424] };
const PATH: readonly Stop[] = [
  { time: 1.2, at: [CLICK.x, CLICK.y] },
  { time: 2.5, at: [CLICK.x, CLICK.y] },
  { time: 3.4, at: [398, 108] },
  { time: 4.7, at: [398, 108] },
  { time: LOOP, at: START.at },
];

const wrap = (time: number) => ((time % LOOP) + LOOP) % LOOP;

function pointerAt(time: number): Point {
  const now = wrap(time);
  let from = START;
  for (const to of PATH) {
    if (now <= to.time) {
      const k = ease((now - from.time) / (to.time - from.time));
      return [from.at[0] + (to.at[0] - from.at[0]) * k, from.at[1] + (to.at[1] - from.at[1]) * k];
    }
    from = to;
  }
  return START.at;
}

function mug(g: Context, x: number, y: number) {
  g.save();
  g.translate(x, y);
  g.scale(1.05, 1.05);
  g.strokeStyle = "#2f55d4";
  g.lineWidth = 11;
  g.beginPath();
  g.arc(86, 58, 21, -1.4, 1.4);
  g.stroke();
  box(g, 16, 22, 70, 78, [6, 6, 18, 18], "#3b66ee");
  box(g, 16, 22, 70, 10, [6, 6, 0, 0], "#23419f");
  box(g, 27, 42, 8, 40, 4, "#86a2ff");
  g.restore();
}

function cart(g: Context) {
  g.strokeStyle = "#14182b";
  g.lineWidth = 2.4;
  g.lineJoin = "round";
  g.beginPath();
  g.moveTo(376, 92);
  g.lineTo(382, 92);
  g.lineTo(387, 110);
  g.lineTo(403, 110);
  g.lineTo(407, 97);
  g.lineTo(384, 97);
  g.stroke();
  disc(g, 389, 116, 2.4, "#14182b");
  disc(g, 401, 116, 2.4, "#14182b");
}

function appWindow(g: Context, { x, y, w, h }: Rect, name: string) {
  shadowed(g, "#0006", 26, 10, () => box(g, x, y, w, h, 10, "#fff"));
  box(g, x, y, w, 32, [10, 10, 0, 0], "#e7e9ef");
  write(g, name, x + 14, y + 21, 13, "#3c4152", 500);
  g.strokeStyle = "#3c4152";
  g.lineWidth = 1.5;
  g.beginPath();
  g.moveTo(x + w - 21, y + 12);
  g.lineTo(x + w - 13, y + 20);
  g.moveTo(x + w - 13, y + 12);
  g.lineTo(x + w - 21, y + 20);
  g.stroke();
}

/**
 * A desktop where one click on a shop's button adds two mugs. It depends only
 * on the time, so a recording is just a list of time intervals. The pointer
 * follows its path, unless `pointer` puts it elsewhere.
 */
export function drawScene(g: Context, time: number, text: SceneText, pointer?: Point) {
  const now = wrap(time);
  const pressed = now > CLICK.time && now < CLICK.time + 0.2;

  g.fillStyle = "#2c3350";
  g.fillRect(0, 0, WIDTH, HEIGHT);
  g.fillStyle = "#39426a";
  g.beginPath();
  g.moveTo(0, 480);
  g.lineTo(0, 330);
  g.lineTo(190, 210);
  g.lineTo(360, 340);
  g.lineTo(520, 180);
  g.lineTo(720, 330);
  g.lineTo(720, 480);
  g.fill();

  appWindow(g, SHOP, text.shop);
  box(g, 62, 96, 142, 160, 10, "#eef1fb");
  mug(g, 76, 116);
  write(g, text.product, 226, 150, 25, "#14182b", 700);
  write(g, text.price, 226, 182, 18, "#4b5268");
  write(g, text.quantity, 226, 220, 15, "#4b5268");
  box(g, 226, 268, 150, 46, 8, pressed ? "#123bb5" : "#2354e6");
  write(g, text.add, 301, 297, 17, "#fff", 600, "center");
  cart(g);
  if (now > CLICK.time + 0.15 && now < 5.5) {
    const pop = 1 + 0.7 * Math.max(0, 1 - Math.abs(now - CLICK.time - 0.3) / 0.16);
    disc(g, 412, 88, 11 * pop, "#d81f2a");
    write(g, "2", 412, 93, 14, "#fff", 700, "center");
  }

  appWindow(g, CHAT, text.chat);
  box(g, 482, 142, 172, 62, 10, "#eceef4");
  write(g, text.complaint[0], 494, 168, 15, "#14182b");
  write(g, text.complaint[1], 494, 189, 15, "#14182b");
  box(g, 546, 216, 124, 40, 10, "#d5e2ff");
  write(g, text.request, 608, 241, 15, "#14182b", 400, "center");
  box(g, 482, 284, 188, 34, 8, "#f3f4f8");
  write(g, text.message, 494, 306, 14, "#646b80");

  box(g, 0, 448, WIDTH, 32, 0, "#11131c");
  box(g, 628, 456, 16, 16, 4, "#e93434");
  write(g, text.clock, 706, 469, 13, "#fff", 500, "right");

  const [x, y] = pointer ?? pointerAt(now);
  arrow(g, x, y, 1.15);
}

/** Darkens everything outside the area. */
export function shade(g: Context, area: Rect) {
  g.fillStyle = "rgb(8 9 16 / 0.6)";
  g.beginPath();
  g.rect(0, 0, WIDTH, HEIGHT);
  g.rect(area.x, area.y, area.w, area.h);
  g.fill("evenodd");
}

export function outline(g: Context, area: Rect, color: string) {
  g.strokeStyle = color;
  g.lineWidth = 3;
  g.strokeRect(area.x - 1.5, area.y - 1.5, area.w + 3, area.h + 3);
}

export const dimensions = (area: Rect) => `${Math.round(area.w)} × ${Math.round(area.h)}`;

/** The label with the size of the area, as in the app's selector. */
export function sizeLabel(g: Context, area: Rect, x: number, y: number) {
  box(g, x, y, 96, 27, 6, "#161616");
  write(g, dimensions(area), x + 48, y + 18.5, 14, "#fff", 600, "center");
}
