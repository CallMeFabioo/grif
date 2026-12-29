import type { Context, Rect } from "./draw";

export const WIDTH = 1360;
export const HEIGHT = 501;
export const TRAM: Rect = { x: 447, y: 119, w: 466, h: 256 };

function asset(url: string) {
  const image = new Image();
  image.src = url;
  return image;
}

const coast = asset("/coast.webp");
const tram = asset("/tram.webp");
const decoded = Promise.all([coast.decode(), tram.decode()]);

// Blend the moving track into the grass, keeping the distant shore stationary.
const track = document.createElement("canvas");
track.width = WIDTH;
track.height = HEIGHT - 306;
export const loaded = decoded.then(() => {
  const g = track.getContext("2d")!;
  g.drawImage(coast, 0, -306, WIDTH, HEIGHT);
  const fade = g.createLinearGradient(0, 0, 0, 37);
  fade.addColorStop(0, "transparent");
  fade.addColorStop(1, "black");
  g.globalCompositeOperation = "destination-in";
  g.fillStyle = fade;
  g.fillRect(0, 0, WIDTH, track.height);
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
export function drawScene(g: Context, t: number) {
  g.drawImage(coast, 0, 0, WIDTH, HEIGHT);
  g.fillStyle = "#fff";
  for (let i = 0; i < 120; i++) {
    const light = Math.sin(i * 11 + t * 4);
    if (light < 0.65) continue;
    const x = 260 + ((i * 197) % 1060),
      y = 245 + ((i * 53) % 65);
    g.globalAlpha = light;
    g.fillRect(x, y, 6 * light, 1.6);
    if (light > 0.94) g.fillRect(x + 2, y - 2, 1.4, 5);
  }
  g.globalAlpha = 1;
  const distance = t * 114;
  const offset = distance % (2 * WIDTH);
  for (let i = 0; i < 3; i++) {
    g.save();
    g.translate((i + (i % 2)) * WIDTH - offset, 306);
    if (i % 2) g.scale(-1, 1);
    g.drawImage(track, 0, 0);
    g.restore();
  }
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
}

export function drawCrop(g: Context, area: Rect, time: number) {
  const sx = g.canvas.width / area.w,
    sy = g.canvas.height / area.h;
  g.setTransform(sx, 0, 0, sy, -area.x * sx, -area.y * sy);
  drawScene(g, time);
}
