import { landscapes, type Sky } from "./journey";
import type { Context, Rect } from "./draw";

export const WIDTH = 1360;
export const HEIGHT = 501;
export const TRAM: Rect = { x: 447, y: 119, w: 466, h: 256 };

function asset(url: string) {
  const image = new Image();
  image.src = url;
  return image;
}

const tram = asset("/tram.webp");
const backdrop = document.createElement("canvas");
type Renderer = NonNullable<Awaited<typeof landscapes>>;
let paint: ReturnType<Renderer["create"]> | undefined;
let glitter: Renderer["glitter"] | undefined;
export const loaded = Promise.all([landscapes, tram.decode()]).then(async ([renderer]) => {
  if (renderer) {
    paint = renderer.create(backdrop, "tram");
    glitter = renderer.glitter;
    return true;
  }
  const coast = asset("/coast.webp");
  await coast.decode();
  backdrop.width = WIDTH;
  backdrop.height = HEIGHT;
  backdrop.getContext("2d")!.drawImage(coast, 0, 0, WIDTH, HEIGHT);
  return false;
});

function pole(g: Context, x: number) {
  g.save();
  g.translate(x, 0);
  g.fillStyle = "#19274655";
  g.beginPath();
  g.moveTo(-5, 362);
  g.lineTo(-110, 398);
  g.lineTo(-95, 398);
  g.lineTo(8, 362);
  g.fill();
  g.lineWidth = 3;
  g.strokeStyle = "#332a2b";
  g.beginPath();
  g.moveTo(0, 180);
  g.quadraticCurveTo(10, 142, 59, 142);
  g.lineTo(0, 142);
  g.stroke();
  const paint = g.createLinearGradient(-6, 0, 6, 0);
  paint.addColorStop(0, "#393340");
  paint.addColorStop(0.45, "#b29272");
  paint.addColorStop(1, "#ffe1b0");
  g.fillStyle = paint;
  g.beginPath();
  g.roundRect(-6, 119, 12, 244, [6, 6, 0, 0]);
  g.fill();
  for (const y of [126, 140, 173, 333]) {
    g.fillStyle = "#383339";
    g.fillRect(-8, y, 16, 4);
    g.fillStyle = "#f5c985";
    g.fillRect(1, y, 5, 1);
  }
  g.restore();
}

// Every frame is a function of scene time. Playback and GIF export can therefore
// reproduce a crop without retaining a sequence of full-resolution screenshots.
export function drawScene(g: Context, t: number, sky: Sky) {
  paint?.(t, false, sky);
  g.save();
  g.imageSmoothingEnabled = false;
  g.drawImage(backdrop, 0, 0, WIDTH, HEIGHT);
  g.restore();
  const distance = t * 114;
  g.fillStyle = "#2e262a";
  g.fillRect(0, 144, WIDTH, 1.6);
  for (let x = 285 - (distance % 800); x < WIDTH + 120; x += 800) pole(g, x);

  const x = 680 + 19 * Math.sin(t * 1.1);
  g.fillStyle = "#211e2aba";
  g.beginPath();
  g.ellipse(x - 14, 346, 192, 6, 0, 0, Math.PI * 2);
  g.fill();
  g.drawImage(tram, x - 205, 141 + 0.55 * Math.sin(t * 16), 410, 205);
  for (const axle of [-85, 88]) {
    const angle = (distance + x) / 18;
    g.fillStyle = "#dfab6c";
    g.beginPath();
    g.arc(x + axle + 5 * Math.cos(angle), 328 + 5 * Math.sin(angle), 1.2, 0, Math.PI * 2);
    g.fill();
  }
  glitter?.(g, t, sky);
}
