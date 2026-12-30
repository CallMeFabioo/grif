import url from "../../lab/lab.wasm?url";
import { open } from "../lab/wasm";

const scenes = ["tram", "record", "show", "edit", "cabin", "send", "observatory", "aurora", "dawn"];

export interface Sky {
  theme: number;
  transition?: { from: number; time: number };
  particles?: { x: number; y: number; time: number; click: boolean }[];
}

async function load() {
  const { lab, alloc } = open(await WebAssembly.compileStreaming(fetch(url)));
  // All paints are synchronous. Each canvas copies its image before the next
  // scene reuses the same Wasm scratch space.
  const address = alloc(4 * Math.max(680 * 251, 960 * 160));
  const previous = alloc(680 * 251 * 4);
  const sampleAddress = alloc(48 * 4 * 4);
  const samples = new Int32Array(lab.memory.buffer, sampleAddress, 48 * 4);
  const overlay = document.createElement("canvas");
  overlay.width = 680;
  overlay.height = 251;
  const pixels = new ImageData(
    new Uint8ClampedArray(lab.memory.buffer, address, 680 * 251 * 4),
    680,
    251,
  );
  function glitter(g: CanvasRenderingContext2D, time: number, { particles, theme }: Sky) {
    if (!particles?.length) return;
    let count = 0;
    for (let i = particles.length - 1; i >= 0 && count < samples.length; i--) {
      const p = particles[i]!;
      const age = Math.round((time - p.time) * 1000);
      if (age >= 1200) break;
      if (age < 0 || (!p.click && age >= 400)) continue;
      samples[count++] = p.x / 2;
      samples[count++] = p.y / 2;
      samples[count++] = age;
      samples[count++] = Number(p.click);
    }
    if (!count) return;
    lab.glitter(address, 680 * 251, theme, samples.byteOffset, count);
    overlay.getContext("2d")!.putImageData(pixels, 0, 0);
    g.save();
    g.imageSmoothingEnabled = false;
    g.drawImage(overlay, 0, 0, 1360, 501);
    g.restore();
  }
  function create(canvas: HTMLCanvasElement, name: string) {
    const id = scenes.indexOf(name);
    const g = canvas.getContext("2d")!;
    let image: ImageData | undefined;
    let last = -1;
    let lastTheme = -1;
    let lastTransition: Sky["transition"];
    let cachedSky: Sky["transition"];
    let burst = -1200;
    canvas
      .closest("[data-group]")
      ?.querySelector(".rows")
      ?.addEventListener("click", () => {
        burst = performance.now();
      });
    return (seconds: number, calm = false, sky?: Sky) => {
      const theme = sky?.theme ?? 0;
      const transition = sky?.transition;
      const clock = Math.round(seconds * 1000);
      const width =
        id === 0 ? 680 : Math.min(960, Math.max(320, Math.round(canvas.clientWidth / 2)));
      const height = id === 0 ? 251 : 160;
      if (!image || image.width !== width) {
        canvas.width = width;
        canvas.height = height;
        image = new ImageData(
          new Uint8ClampedArray(lab.memory.buffer, address, width * height * 4),
          width,
          height,
        );
      } else if (clock === last && theme === lastTheme && transition === lastTransition) return;
      lastTransition = transition;
      const age = transition ? clock - Math.round(transition.time * 1000) : -1;
      if (transition && age >= 0 && age < 800 && cachedSky !== transition) {
        lab.journey(
          previous,
          width * height,
          width,
          id,
          clock - age,
          0,
          -1,
          transition.from,
          0,
          0,
          -1,
        );
        cachedSky = transition;
      }
      lastTheme = theme;
      last = clock;
      const shift =
        calm || !id ? 0 : Math.round(24 * (canvas.getBoundingClientRect().top / innerHeight - 0.5));
      lab.journey(
        address,
        width * height,
        width,
        id,
        clock,
        shift,
        calm ? -1 : clock - burst,
        theme,
        previous,
        transition ? width * height : 0,
        age,
      );
      g.putImageData(image, 0, 0);
    };
  }
  return { create, glitter };
}

export const landscapes = load().catch(() => null);
