import { fetchRelease, isMac } from "../scripts/release";
import url from "../../lab/lab.wasm?url";
import Encoder from "./encode?worker";
import { open, type Recording } from "./wasm";

const root = document.querySelector<HTMLElement>(".lab")!;
const status = root.querySelector<HTMLElement>("[role=status]")!;
const windows = root.querySelector<HTMLAnchorElement>("[data-os=windows]")!;
const mac = root.querySelector<HTMLAnchorElement>("[data-os=macos]")!;
if (isMac(navigator.userAgent, navigator.maxTouchPoints)) windows.before(mac);
void fetchRelease().then((release) => {
  if (release?.files.windows) windows.href = release.files.windows.url;
  if (release?.files.macos) mac.href = release.files.macos.url;
});

function start(module: WebAssembly.Module) {
  const canvas = root.querySelector("canvas")!;
  const ctx = canvas.getContext("2d", { alpha: false })!;
  const capture = root.querySelector<HTMLElement>(".capture")!;
  const area = root.querySelector<HTMLElement>(".area")!;
  const themes = root.querySelector<HTMLElement>(".themes")!;
  const buttons = themes.querySelectorAll("button");
  const play = root.querySelector<HTMLButtonElement>("#play")!;
  const reset = root.querySelector<HTMLButtonElement>("#reset")!;
  const intro = root.querySelector<HTMLElement>(".intro")!;
  const record = root.querySelector<HTMLButtonElement>("#record")!;
  const label = record.querySelector("span")!;
  const ready = label.textContent;
  const pause = play.ariaLabel;
  const result = root.querySelector("dialog")!;
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const { lab, alloc } = open(module);
  // Reserve once. Changing the viewport or recording again never grows the heap.
  const screen = alloc(960 * 640 * 4);
  const previous = alloc(960 * 640 * 4);
  const trail = alloc(24 * 4);
  const box = alloc(16);
  const frames = alloc(384 * 240 * 30 * 4);
  const rect = new Int32Array(lab.memory.buffer, box, 4);
  const points = new Int32Array(lab.memory.buffer, trail, 24);
  points.fill(-1);
  let transition = -1000;
  let pointer: { x: number; y: number } | undefined;
  let image: ImageData;
  let theme = 0,
    clock = 0,
    last = 0;
  let x = -1,
    y = -1,
    sx = 0,
    sy = 0,
    burst = -2000;
  let playing = !motion.matches;
  let session: { start: number; count: number } | undefined;
  let drag: { id: number; dx: number; dy: number } | undefined;
  let pending = 0;

  function position() {
    const left = rect[0]!,
      top = rect[1]!,
      w = rect[2]!,
      h = rect[3]!;
    capture.style.setProperty("--x", (left / canvas.width) * 100 + "%");
    capture.style.setProperty("--y", (top / canvas.height) * 100 + "%");
    capture.style.setProperty("--w", (w / canvas.width) * 100 + "%");
    capture.style.setProperty("--h", (h / canvas.height) * 100 + "%");
    capture.classList.toggle("above", (1 - (top + h) / canvas.height) * canvas.clientHeight < 125);
    capture.classList.toggle("moved", x >= 0);
    const bounds = intro.getBoundingClientRect();
    const scene = canvas.getBoundingClientRect();
    intro.classList.toggle(
      "covered",
      x >= 0 &&
        (left / canvas.width) * scene.width < bounds.right &&
        (top / canvas.height) * scene.height < bounds.bottom - scene.top,
    );
  }

  function draw() {
    rect[0] = x;
    rect[1] = y;
    const { width, height } = canvas;
    lab.paint(
      screen,
      width * height,
      width,
      height,
      clock % 86400000,
      theme,
      sx,
      sy,
      clock - burst,
      box,
      4,
      previous,
      width * height,
      clock - transition,
      trail,
      points.length,
    );
    ctx.putImageData(image, 0, 0);
  }

  function resize() {
    const portrait = matchMedia("(max-width:760px),(max-aspect-ratio:1/1)").matches;
    const ratio = canvas.clientWidth / canvas.clientHeight;
    const h = portrait ? 640 : 440;
    const w = portrait
      ? Math.min(470, Math.max(280, Math.round(h * ratio)))
      : Math.min(960, Math.max(470, Math.round(h * ratio)));
    if (session || (image && canvas.width === w && canvas.height === h)) {
      position();
      return;
    }
    transition = -1000;
    points.fill(-1);
    canvas.width = w;
    canvas.height = h;
    image = new ImageData(new Uint8ClampedArray(lab.memory.buffer, screen, w * h * 4), w, h);
    x = y = -1;
    draw();
    position();
  }

  function animate() {
    if (!pending && (playing || session) && !result.open && !document.hidden)
      pending = requestAnimationFrame(tick);
  }

  function tick(now: number) {
    pending = 0;
    if (!(playing || session) || document.hidden || result.open) return;
    if (now - last >= 32) {
      clock += Math.min(100, now - last);
      last = now;
      points.copyWithin(2, 0, points.length - 2);
      points[0] = pointer?.x ?? -1;
      points[1] = pointer?.y ?? -1;
      pointer = undefined;
      draw();
      if (session) {
        const elapsed = clock - session.start;
        if (elapsed >= session.count * 100 && session.count < 30) {
          lab.crop(
            screen,
            canvas.width * canvas.height,
            canvas.width,
            box,
            4,
            frames,
            rect[2]! * rect[3]! * 30,
            session.count++,
          );
        }
        label.textContent =
          record.dataset["stop"] + " · " + Math.max(1, Math.ceil((3000 - elapsed) / 1000));
        if (session.count === 30 && elapsed >= 3000) finish();
      }
    }
    animate();
  }

  function updateControls() {
    play.classList.toggle("paused", !playing);
    play.ariaLabel = playing ? pause : play.dataset["resume"]!;
    play.disabled = !!session;
    reset.disabled = !!session;
    record.classList.toggle("live", !!session);
    label.textContent = ready;
    animate();
  }

  function finish() {
    const width = rect[2]!,
      height = rect[3]!;
    const copy = new Uint32Array(lab.memory.buffer, frames, width * height * 30).slice();
    session = undefined;
    resize();
    updateControls();
    record.disabled = true;
    label.textContent = record.dataset["busy"]!;
    const worker = new Encoder();
    const done = (blob: Blob | null) => {
      worker.terminate();
      record.disabled = false;
      label.textContent = ready;
      if (!blob) {
        status.textContent = status.dataset["retry"]!;
        return;
      }
      const href = URL.createObjectURL(blob);
      result.querySelector("img")!.src = href;
      result.querySelector("a")!.href = href;
      result.onclose = () => {
        URL.revokeObjectURL(href);
        animate();
      };
      result.showModal();
    };
    worker.onmessage = (event: MessageEvent<Blob | null>) => done(event.data);
    worker.onerror = () => done(null);
    worker.postMessage({ module, width, height, frames: copy } satisfies Recording, [copy.buffer]);
  }

  function move(cx: number, cy: number) {
    if (session) return;
    x = Math.max(0, cx);
    y = Math.max(0, cy);
    draw();
    position();
  }

  const point = (e: PointerEvent) => {
    const bounds = canvas.getBoundingClientRect();
    return {
      x: ((e.clientX - bounds.left) * canvas.width) / bounds.width,
      y: ((e.clientY - bounds.top) * canvas.height) / bounds.height,
    };
  };
  area.onpointerdown = (e) => {
    if (session || !e.isPrimary || e.button !== 0) return;
    area.setPointerCapture(e.pointerId);
    const p = point(e);
    drag = {
      id: e.pointerId,
      dx: p.x - rect[0]! - rect[2]! / 2,
      dy: p.y - rect[1]! - rect[3]! / 2,
    };
  };
  area.onpointermove = (e) => {
    if (drag?.id !== e.pointerId) return;
    const p = point(e);
    move(p.x - drag.dx, p.y - drag.dy);
  };
  area.onlostpointercapture = () => {
    drag = undefined;
  };
  function restore() {
    x = y = -1;
    draw();
    position();
    area.focus({ preventScroll: true });
  }
  reset.onclick = restore;
  area.onkeydown = (e) => {
    if (session) return;
    if (e.key === "Home") {
      restore();
      return;
    }
    const step = e.shiftKey ? 20 : 5;
    const dx = Number(e.key === "ArrowRight") - Number(e.key === "ArrowLeft");
    const dy = Number(e.key === "ArrowDown") - Number(e.key === "ArrowUp");
    if (!dx && !dy) return;
    e.preventDefault();
    move(rect[0]! + rect[2]! / 2 + dx * step, rect[1]! + rect[3]! / 2 + dy * step);
  };
  root.addEventListener("pointermove", (e) => {
    if (playing && !motion.matches) pointer = point(e);
  });
  root.addEventListener("pointerdown", (e) => {
    if (
      (!playing && !session) ||
      (e.target instanceof Element && e.target.closest("a,button,dialog"))
    )
      return;
    const p = point(e);
    sx = p.x;
    sy = p.y;
    burst = clock;
  });
  buttons.forEach(
    (button, i) =>
      (button.onclick = () => {
        if (theme === i) return;
        if (playing && !motion.matches) {
          new Uint8Array(lab.memory.buffer, previous, image.data.length).set(image.data);
          transition = clock;
        } else transition = -1000;
        theme = i;
        buttons.forEach((b) => (b.ariaPressed = String(b === button)));
        draw();
      }),
  );
  play.onclick = () => {
    playing = !playing;
    updateControls();
  };
  motion.onchange = () => {
    playing = !motion.matches;
    points.fill(-1);
    transition = -1000;
    draw();
    updateControls();
  };
  record.onclick = () => {
    status.textContent = "";
    session = session ? undefined : { start: clock, count: 0 };
    if (!session) resize();
    updateControls();
  };
  document.addEventListener("visibilitychange", () => {
    last = performance.now();
    animate();
  });
  resize();
  new ResizeObserver(resize).observe(canvas);
  themes.hidden = capture.hidden = false;
  updateControls();
}

void WebAssembly.compileStreaming(fetch(url))
  .then(start)
  .catch(() => {
    status.textContent = status.dataset["failed"]!;
  });
