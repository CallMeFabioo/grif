import url from "../../lab/lab.wasm?url";
import { open } from "../lab/wasm";

const scenes = ["tram", "record", "show", "edit", "cabin", "send", "observatory", "aurora", "dawn"];

async function load() {
  const { lab, alloc } = open(await WebAssembly.compileStreaming(fetch(url)));
  // All paints are synchronous. Each canvas copies its image before the next
  // scene reuses the same Wasm scratch space.
  const address = alloc(4 * Math.max(680 * 251, 960 * 160));
  return (canvas: HTMLCanvasElement, name: string) => {
    const id = scenes.indexOf(name);
    const g = canvas.getContext("2d")!;
    let image: ImageData | undefined;
    let last = -1;
    let lastTheme = -1;
    let burst = -1200;
    canvas
      .closest("[data-group]")
      ?.querySelector(".rows")
      ?.addEventListener("click", () => {
        burst = performance.now();
      });
    return (seconds: number, calm = false, theme = 0) => {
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
      } else if (clock === last && theme === lastTheme) return;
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
      );
      g.putImageData(image, 0, 0);
    };
  };
}

export const landscapes = load().catch(() => null);
