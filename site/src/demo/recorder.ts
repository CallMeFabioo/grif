import { bindThemes } from "../lab/themes";
import { Clip, renderArea, type Cursor, type Effects } from "./clip";
import type { ClientText } from "../i18n/types";
import { clamp, type Point } from "./draw";
import { downloadGif, outputSize } from "./export";
import { areaBetween, isLargeEnough, Recording } from "./recording";
import { drawScene, HEIGHT, loaded, TRAM, WIDTH } from "./scene";

type State =
  | { phase: "ready" | "selecting" }
  | { phase: "recording" | "paused"; recording: Recording }
  | { phase: "saved"; clip: Clip };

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

  readonly #themes: HTMLElement;
  #effects: Effects = { theme: 0, zoom: false, halo: false };
  #point: Point | undefined;
  #path: Cursor[] = [];
  readonly #tools: HTMLButtonElement[];
  readonly #onClip: (clip: Clip) => void;

  constructor(root: HTMLElement, text: ClientText, onClip: (clip: Clip) => void) {
    this.#onClip = onClip;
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
      delete this.#effects.transition;
      delete this.#effects.particles;
      this.#update();
    });
    this.#motion.onclick = () => {
      this.#playing = !this.#playing;
      this.#update();
    };
    this.#themes = find(root, ".themes");
    this.#effects.theme = bindThemes(this.#themes, (theme) => {
      if (!motion.matches && this.#playing)
        this.#effects.transition = { from: this.#effects.theme, time: this.#clock };
      else delete this.#effects.transition;
      this.#effects.theme = theme;
      this.draw();
    });
    this.#tools = Array.from(root.querySelectorAll<HTMLButtonElement>("[data-tool]"));
    for (const tool of this.#tools) tool.onclick = () => this.#apply(tool.dataset["tool"]!);
    this.#first.onclick = () => this.#firstAction();
    this.#second.onclick = () => {
      const state = this.#state;
      if (state.phase === "recording" || state.phase === "paused") this.#stop(state.recording);
      else {
        if (state.phase === "ready") {
          this.#area = TRAM;
          this.#effects = { theme: this.#effects.theme, zoom: false, halo: false };
          this.#point = undefined;
          this.#path = [];
        }
        this.#set({ phase: "ready" });
      }
    };
    const track = (event: PointerEvent) => {
      if (this.#state.phase === "saved" || !event.isPrimary) return;
      const box = this.canvas.getBoundingClientRect();
      const scale = this.canvas.height / box.height;
      const px = (event.clientX - box.left) * scale + this.#left;
      const py = (event.clientY - box.top) * scale + this.#top;
      if (!motion.matches && (this.#playing || this.#state.phase === "recording")) {
        const particles = (this.#effects.particles ??= []);
        const click = event.type === "pointerdown";
        const last = particles.at(-1);
        const sample = { time: this.#clock, x: px, y: py, click };
        if (last?.time !== this.#clock) particles.push(sample);
        else if (!last.click || click) particles[particles.length - 1] = sample;
      }
      if (!this.#effects.halo && !this.#effects.zoom) return;
      const { x, y, w, h } = this.#area;
      if (px >= x && px <= x + w && py >= y && py <= y + h) this.#point = [px, py];
    };
    this.canvas.addEventListener("pointermove", track);
    this.canvas.addEventListener("pointerdown", (event) => {
      track(event);
      this.#drag(event);
    });
    this.canvas.addEventListener("keydown", (event) => this.#key(event));
    this.#speed.onchange = () => {
      if (this.#state.phase === "saved") {
        this.#state.clip.speed = Number(this.#speed.value);
        this.#onClip(this.#state.clip);
        this.edited();
      }
    };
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
      .then((hasThemes) => {
        this.#themes.hidden = !hasThemes;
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

  edited() {
    if (this.#state.phase !== "saved") return;
    this.#elapsed = 0;
    this.#speed.value = String(this.#state.clip.speed);
    this.#update();
  }

  #apply(tool: string) {
    const { x, y, w, h } = this.#area;
    if (tool === "replay") {
      const replay = new Recording();
      replay.start(Math.max(0, this.#clock - 4));
      replay.advance(this.#clock);
      this.#stop(replay);
      return;
    }
    if (tool === "mask") {
      if (this.#effects.mask) delete this.#effects.mask;
      else this.#effects.mask = { x: x + w * 0.18, y: y + h * 0.45, w: w * 0.27, h: h * 0.28 };
    } else if (tool === "zoom" || tool === "halo") {
      this.#effects[tool] = !this.#effects[tool];
      this.#point = [x + w / 2, y + h / 2];
    }
    this.#update();
  }

  advance(seconds: number) {
    const state = this.#state;
    if (state.phase === "saved") {
      if (this.#playing) this.#elapsed += seconds;
      return;
    }
    if (this.#playing || state.phase === "recording") {
      const previous = this.#clock;
      this.#clock += seconds;
      if (previous < 0.2 && this.#clock >= 0.2 && state.phase === "ready") this.#update();
    }
    if (
      this.#point &&
      state.phase !== "paused" &&
      this.#path.at(-1)?.point !== this.#point &&
      (this.#effects.zoom || this.#effects.halo)
    ) {
      if (this.#path.at(-1)?.time === this.#clock) this.#path.pop();
      this.#path.push({ time: this.#clock, point: this.#point });
      // Keep pointer samples for replay and the whole active capture, even across pauses.
      if (state.phase === "ready") this.#path = this.#path.filter((p) => p.time >= this.#clock - 4);
    }
    // Replay can start four seconds ago, with a burst already in flight.
    const particles = this.#effects.particles;
    if (particles && state.phase === "ready") {
      while (particles.length && particles[0]!.time < this.#clock - 5.2) particles.shift();
    }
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
    drawScene(g, this.#clock, this.#effects);
    const state = this.#state;
    if (state.phase !== "saved") {
      if (this.#effects.zoom || this.#effects.halo || this.#effects.mask)
        renderArea(g, this.#area, this.#clock, this.#effects, this.#point);
      return;
    }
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
    state.clip.paint(g, state.clip.frameAt(this.#elapsed));
    g.restore();
  }

  #firstAction() {
    const state = this.#state;
    if (state.phase === "saved") {
      void this.#download(state.clip);
    } else if (state.phase === "recording") {
      this.#set({ phase: "paused", recording: state.recording });
    } else if (state.phase === "ready" || state.phase === "paused") {
      const recording = state.phase === "paused" ? state.recording : new Recording();
      if (this.#point) this.#path.push({ time: this.#clock, point: this.#point });
      recording.start(this.#clock);
      this.#set({ phase: "recording", recording });
    }
  }

  async #download(clip: Clip) {
    this.#busy = true;
    this.#update();
    let failed = false;
    try {
      await downloadGif(clip);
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
    const clip = new Clip(this.#area, recording, { ...this.#effects }, this.#path.slice());
    delete this.#effects.particles;
    delete this.#effects.transition;
    this.#set({ phase: "saved", clip });
    this.#onClip(clip);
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
    delete this.#effects.mask;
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
    const oldMask = this.#effects.mask;
    const masking = oldMask && sx >= x && sx <= x + w && sy >= y && sy <= y + h;
    const listening = new AbortController();
    const { signal } = listening;
    const finish = (keep: boolean) => {
      listening.abort();
      if (!keep || !isLargeEnough(this.#area)) this.#area = before;
      if (
        oldMask &&
        (!keep || !this.#effects.mask || this.#effects.mask.w < 6 || this.#effects.mask.h < 6)
      )
        this.#effects.mask = oldMask;
      if (this.#area !== before && !masking) delete this.#effects.mask;
      this.#set({ phase: "ready" });
    };
    this.canvas.setPointerCapture(down.pointerId);
    this.canvas.addEventListener(
      "pointermove",
      (event) => {
        if (event.pointerId !== down.pointerId) return;
        const [px, py] = place(event);
        if (this.#state.phase === "ready" && Math.hypot(px - sx, py - sy) < 4 * scale) return;
        if (masking)
          this.#effects.mask = areaBetween([sx, sy], [clamp(px, x, x + w), clamp(py, y, y + h)]);
        else if (!near) this.#area = areaBetween([sx, sy], [px, py]);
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
    document.documentElement.dataset["grif"] = phase;
    for (const button of this.#themes.querySelectorAll("button"))
      button.disabled = phase !== "ready";
    for (const tool of this.#tools) {
      const name = tool.dataset["tool"];
      tool.disabled =
        !this.#loaded || phase !== "ready" || (name === "replay" && this.#clock < 0.2);
      if (name === "halo" || name === "mask" || name === "zoom")
        tool.ariaPressed = String(Boolean(this.#effects[name]));
    }
    this.#hint.textContent =
      phase === "ready" && this.#effects.mask
        ? text.drawMask
        : phase === "ready" && (this.#effects.zoom || this.#effects.halo)
          ? text.track
          : text.hints[phase];
    this.#frame.hidden = phase === "saved";
    this.#speed.hidden = phase !== "saved";
    this.#motion.disabled = phase === "recording" || phase === "selecting";
    const playing = this.#playing || phase === "recording";
    this.#motion.toggleAttribute("data-playing", playing);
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
      if (state.phase === "saved")
        this.#time.textContent =
          state.clip.duration.toLocaleString(document.documentElement.lang, {
            minimumFractionDigits: 1,
            maximumFractionDigits: 2,
          }) + " s";
      else if ("recording" in state) this.#showTime(state.recording);
      else this.#time.textContent = "00:00";
    }
    this.#place();
  }

  #showTime(recording: Recording) {
    const seconds = recording.duration;
    const value = "00:" + String(Math.floor(seconds)).padStart(2, "0");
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
