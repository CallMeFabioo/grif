import type { ClientText } from "../i18n/types";
import { clamp, type Point } from "./draw";
import { downloadGif, outputSize } from "./export";
import { areaBetween, isLargeEnough, Recording } from "./recording";
import { drawScene, HEIGHT, loaded, TRAM, WIDTH } from "./scene";

type State =
  | { phase: "ready" | "selecting" }
  | { phase: "recording" | "paused"; recording: Recording }
  | { phase: "saved"; recording: Recording };

const find = <T extends Element>(root: Element, selector: string): T => {
  const element = root.querySelector<T>(selector);
  if (!element) throw new Error(`Missing ${selector}`);
  return element;
};

export class Recorder {
  readonly canvas: HTMLCanvasElement;
  readonly #bar: HTMLElement;
  readonly #frame: HTMLElement;
  readonly #time: HTMLElement;
  readonly #label: HTMLElement;
  readonly #first: HTMLButtonElement;
  readonly #second: HTMLButtonElement;
  readonly #speed: HTMLSelectElement;
  readonly #motion: HTMLButtonElement;
  readonly #hint: HTMLElement;
  readonly #text: ClientText;
  #state: State = { phase: "ready" };
  #area = TRAM;
  #clock = 0;
  #elapsed = 0;
  #playing: boolean;
  #loaded = false;
  #busy = false;

  constructor(root: HTMLElement, text: ClientText) {
    this.#text = text;
    this.canvas = find(root, "canvas");
    this.#frame = find(root, ".selection");
    this.#bar = find(root, "[data-bar]");
    this.#time = find(root, "[data-time]");
    this.#label = find(root, "[data-label]");
    this.#first = find(root, "[data-first]");
    this.#second = find(root, "[data-second]");
    this.#speed = find(root, "[data-speed]");
    this.#motion = find(root, "[data-motion]");
    this.#hint = find(root, "[data-hint]");
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    this.#playing = !motion.matches;
    motion.addEventListener("change", () => {
      this.#playing = !motion.matches;
      this.#update();
    });
    this.#motion.onclick = () => {
      this.#playing = !this.#playing;
      this.#update();
    };
    this.#first.onclick = () => this.#firstAction();
    this.#second.onclick = () => {
      const state = this.#state;
      if (state.phase === "recording" || state.phase === "paused") this.#stop(state.recording);
      else {
        if (state.phase === "ready") this.#area = TRAM;
        this.#set({ phase: "ready" });
      }
    };
    this.canvas.addEventListener("pointerdown", (event) => this.#drag(event));
    this.canvas.addEventListener("keydown", (event) => this.#key(event));
    this.#speed.onchange = () => this.#update();
    new ResizeObserver(() => {
      // Cover the stage without stretching the scene. Keep the track and controls
      // visible by cropping sky on wide screens and the sides on narrow ones.
      const ratio = this.canvas.offsetWidth / this.canvas.offsetHeight;
      this.canvas.width = Math.min(WIDTH, Math.round(HEIGHT * ratio));
      this.canvas.height = Math.min(HEIGHT, Math.round(WIDTH / ratio));
      if (this.#state.phase === "ready") this.#fit();
      this.#place();
      this.draw();
    }).observe(this.canvas);
    void loaded
      .then(() => {
        this.#loaded = true;
        this.draw();
        this.#update();
      })
      .catch(() => {
        this.#hint.textContent = text.error;
      });
    this.#update();
  }

  get #left() {
    return (WIDTH - this.canvas.width) / 2;
  }

  get #top() {
    return HEIGHT - this.canvas.height;
  }

  #fit() {
    const { x, y, w, h } = this.#area;
    const width = Math.min(w, this.canvas.width - 20);
    const height = Math.min(h, this.canvas.height - 16);
    this.#area = {
      x: clamp(x, this.#left + 10, WIDTH - this.#left - width - 10),
      y: clamp(y, this.#top + 8, HEIGHT - height - 8),
      w: width,
      h: height,
    };
  }

  advance(seconds: number) {
    const state = this.#state;
    if (state.phase === "saved") {
      if (this.#playing) this.#elapsed += seconds * Number(this.#speed.value);
      return;
    }
    if (this.#playing || state.phase === "recording") this.#clock += seconds;
    if (state.phase === "recording") {
      state.recording.advance(this.#clock);
      if (state.recording.full) this.#stop(state.recording);
      else this.#showTime(state.recording);
    }
  }

  draw() {
    if (!this.#loaded) return;
    const g = this.canvas.getContext("2d")!;
    g.setTransform(1, 0, 0, 1, -this.#left, -this.#top);
    drawScene(g, this.#clock);
    const state = this.#state;
    if (state.phase !== "saved") return;
    g.resetTransform();
    g.fillStyle = "rgb(14 21 49 / 75%)";
    g.fillRect(0, 0, this.canvas.width, this.canvas.height);
    const { x, y, w, h } = this.#area;
    const previewHeight = this.canvas.height * 0.76;
    const scale = Math.min((this.canvas.width - 44) / w, (previewHeight - 35) / h, 2);
    g.save();
    g.translate((this.canvas.width - w * scale) / 2, (previewHeight - h * scale) / 2);
    g.scale(scale, scale);
    g.beginPath();
    g.roundRect(0, 0, w, h, 8 / scale);
    g.clip();
    g.translate(-x, -y);
    drawScene(g, state.recording.at(this.#elapsed));
    g.restore();
  }

  #firstAction() {
    const state = this.#state;
    if (state.phase === "saved") {
      void this.#download(state.recording);
    } else if (state.phase === "recording") {
      this.#set({ phase: "paused", recording: state.recording });
    } else if (state.phase === "ready" || state.phase === "paused") {
      const recording = state.phase === "paused" ? state.recording : new Recording();
      recording.start(this.#clock);
      this.#set({ phase: "recording", recording });
    }
  }

  async #download(recording: Recording) {
    this.#busy = true;
    this.#update();
    let failed = false;
    try {
      await downloadGif(this.#area, recording, Number(this.#speed.value));
    } catch {
      failed = true;
    } finally {
      this.#busy = false;
      this.#update();
      if (failed) this.#hint.textContent = this.#text.error;
    }
  }

  #stop(recording: Recording) {
    this.#elapsed = 0;
    this.#speed.value = "1";
    this.#set({ phase: "saved", recording });
  }

  #set(state: State) {
    this.#state = state;
    if (state.phase === "ready") this.#fit();
    this.#update();
  }

  #key(event: KeyboardEvent) {
    if (this.#state.phase !== "ready") return;
    const dx = Number(event.key === "ArrowRight") - Number(event.key === "ArrowLeft");
    const dy = Number(event.key === "ArrowDown") - Number(event.key === "ArrowUp");
    if (!dx && !dy) return;
    event.preventDefault();
    const { x, y, w, h } = this.#area;
    this.#area = event.shiftKey
      ? {
          x,
          y,
          w: clamp(w + dx * 8, 50, WIDTH - this.#left - x - 6),
          h: clamp(h + dy * 8, 40, HEIGHT - y - 6),
        }
      : { x: x + dx * 8, y: y + dy * 8, w, h };
    this.#fit();
    this.#update();
  }

  #drag(down: PointerEvent) {
    if (down.button || !down.isPrimary || this.#state.phase !== "ready") return;
    const box = this.canvas.getBoundingClientRect();
    const scale = this.canvas.height / box.height;
    const place = (event: PointerEvent): Point => [
      clamp(
        (event.clientX - box.left) * scale + this.#left,
        this.#left + 10,
        WIDTH - this.#left - 10,
      ),
      clamp((event.clientY - box.top) * scale + this.#top, this.#top + 8, HEIGHT - 8),
    ];
    const before = this.#area;
    const { x, y, w, h } = before;
    const [sx, sy] = place(down);
    const margin = 14 * scale;
    const near =
      sx >= x - margin && sx <= x + w + margin && sy >= y - margin && sy <= y + h + margin;
    const edgeX = near && (Math.abs(sx - x) < margin || Math.abs(sx - x - w) < margin);
    const edgeY = near && (Math.abs(sy - y) < margin || Math.abs(sy - y - h) < margin);
    const anchor: Point = [
      edgeX && sx < x + w / 2 ? x + w : x,
      edgeY && sy < y + h / 2 ? y + h : y,
    ];
    const listening = new AbortController();
    const { signal } = listening;
    const finish = (keep: boolean) => {
      listening.abort();
      if (!keep || !isLargeEnough(this.#area)) this.#area = before;
      this.#set({ phase: "ready" });
    };
    this.canvas.setPointerCapture(down.pointerId);
    this.canvas.addEventListener(
      "pointermove",
      (event) => {
        if (event.pointerId !== down.pointerId) return;
        const [px, py] = place(event);
        if (this.#state.phase === "ready" && Math.hypot(px - sx, py - sy) < 4 * scale) return;
        if (!near) this.#area = areaBetween([sx, sy], [px, py]);
        else if (edgeX || edgeY)
          this.#area = areaBetween(anchor, [edgeX ? px : x + w, edgeY ? py : y + h]);
        else
          this.#area = {
            x: clamp(x + px - sx, this.#left + 10, WIDTH - this.#left - w - 10),
            y: clamp(y + py - sy, this.#top + 8, HEIGHT - h - 8),
            w,
            h,
          };
        if (this.#state.phase === "selecting") this.#place();
        else this.#set({ phase: "selecting" });
      },
      { signal },
    );
    this.canvas.addEventListener(
      "pointerup",
      (event) => {
        if (event.pointerId === down.pointerId) finish(true);
      },
      { signal },
    );
    this.canvas.addEventListener(
      "lostpointercapture",
      (event) => {
        if (event.pointerId === down.pointerId) finish(false);
      },
      { signal },
    );
    window.addEventListener(
      "keydown",
      (event) => {
        if (event.key === "Escape") finish(false);
      },
      { signal },
    );
  }

  #update() {
    const state = this.#state;
    const { phase } = state;
    const text = this.#text;
    this.#bar.dataset["phase"] = phase;
    this.#hint.textContent = text.hints[phase];
    this.#frame.hidden = phase === "saved";
    this.#speed.hidden = phase !== "saved";
    this.#motion.disabled = phase === "recording" || phase === "selecting";
    const playing = this.#playing || phase === "recording";
    this.#motion.textContent = playing ? "Ⅱ" : "▶";
    this.#motion.ariaLabel = playing ? text.freeze : text.animate;
    this.#first.disabled =
      this.#second.disabled =
      this.#speed.disabled =
        !this.#loaded || this.#busy;
    if (phase !== "selecting") {
      const [first, second] = {
        ready: [text.record, text.reset],
        recording: [text.pause, text.stop],
        paused: [text.resume, text.stop],
        saved: [this.#busy ? text.busy : text.save, text.again],
      }[phase] as [string, string];
      this.#first.textContent = first;
      this.#second.textContent = second;
      const { width, height } = outputSize(this.#area);
      this.#label.textContent = `${width} × ${height}`;
      if ("recording" in state) this.#showTime(state.recording);
      else this.#time.textContent = "00:00";
    }
    this.#place();
  }

  #showTime(recording: Recording) {
    const seconds = recording.duration;
    const value =
      this.#state.phase === "saved"
        ? (seconds / Number(this.#speed.value)).toLocaleString(document.documentElement.lang, {
            minimumFractionDigits: 1,
            maximumFractionDigits: 1,
          }) + " s"
        : "00:" + String(Math.floor(seconds)).padStart(2, "0");
    if (this.#time.textContent !== value) this.#time.textContent = value;
  }

  #place() {
    const { x, y, w, h } = this.#area;
    const width = this.canvas.offsetWidth;
    const height = this.canvas.offsetHeight;
    const scale = height / this.canvas.height;
    const topEdge = (y - this.#top) * scale;
    Object.assign(this.#frame.style, {
      left: (x - this.#left) * scale + "px",
      top: topEdge + "px",
      width: w * scale + "px",
      height: h * scale + "px",
    });
    const saved = this.#state.phase === "saved";
    const bar = this.#bar;
    const center = saved ? width / 2 : (x + w / 2 - this.#left) * scale;
    const bottom = saved ? height * 0.77 : topEdge + h * scale;
    const limit = height - bar.offsetHeight - 6;
    const top =
      bottom > limit && !saved
        ? Math.max(6, topEdge - bar.offsetHeight - 12)
        : Math.min(limit, bottom + 14);
    bar.style.left = clamp(center - bar.offsetWidth / 2, 4, width - bar.offsetWidth - 4) + "px";
    bar.style.top = top + "px";
  }
}
