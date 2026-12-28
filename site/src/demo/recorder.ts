import type { ClientText } from "../i18n/types";
import { clamp, inside, type Point, type Rect } from "./draw";
import { areaBetween, isLargeEnough, placeBar, Recording } from "./recording";
import {
  dimensions,
  drawScene,
  HEIGHT,
  outline,
  PHASE_COLORS,
  shade,
  SHOP,
  sizeLabel,
  WIDTH,
} from "./scene";

type State =
  | { phase: "ready" }
  | { phase: "selecting"; pointer: Point }
  | { phase: "recording"; recording: Recording }
  | { phase: "paused"; recording: Recording }
  | { phase: "saved"; recording: Recording; since: number };

const TASKBAR = 448;
/** The scene stands still here when the visitor prefers less motion. */
const STILL = 2;

const find = <T extends Element>(root: Element, selector: string): T => {
  const element = root.querySelector<T>(selector);
  if (!element) throw new Error(`Missing ${selector}`);
  return element;
};

/** The small Grif on the first screen. It records the drawn desktop. */
export class Recorder {
  readonly canvas: HTMLCanvasElement;
  readonly #bar: HTMLElement;
  readonly #time: HTMLElement;
  readonly #label: HTMLElement;
  readonly #first: HTMLButtonElement;
  readonly #second: HTMLButtonElement;
  readonly #hint: HTMLElement;
  readonly #text: ClientText;
  readonly #seconds: Intl.NumberFormat;
  #state: State = { phase: "ready" };
  #area: Rect = SHOP;
  #clock = 0;

  constructor(root: HTMLElement, text: ClientText) {
    this.#text = text;
    this.#seconds = new Intl.NumberFormat(document.documentElement.lang, {
      minimumFractionDigits: 1,
      maximumFractionDigits: 1,
    });
    this.canvas = find(root, "canvas");
    this.#bar = find(root, "[data-bar]");
    this.#time = find(root, "[data-time]");
    this.#label = find(root, "[data-label]");
    this.#first = find(root, "[data-first]");
    this.#second = find(root, "[data-second]");
    this.#hint = find(root, "[data-hint]");
    this.#first.addEventListener("click", () => this.#pressFirst());
    this.#second.addEventListener("click", () => this.#pressSecond());
    this.canvas.addEventListener("pointerdown", (event) => this.#drag(event));
    new ResizeObserver(() => this.#place()).observe(this.canvas);
    this.#update();
  }

  /** Moves the scene's clock. Without motion, only a recording moves it. */
  advance(seconds: number, calm: boolean) {
    const state = this.#state;
    if (state.phase !== "recording") {
      if (calm) this.#clock ||= STILL;
      else this.#clock += seconds;
      return;
    }
    this.#clock += seconds;
    state.recording.advance(this.#clock);
    if (state.recording.full) this.#stop(state.recording);
    else this.#showTime(state.recording);
  }

  draw(calm: boolean) {
    const g = this.canvas.getContext("2d");
    if (!g) return;
    const state = this.#state;
    const area = this.#area;
    const { scene } = this.#text;
    g.setTransform(2, 0, 0, 2, 0, 0);
    drawScene(g, this.#clock, scene, state.phase === "selecting" ? state.pointer : undefined);
    if (state.phase === "selecting") {
      shade(g, area);
      outline(g, area, "#fff");
      sizeLabel(g, area, Math.min(area.x, WIDTH - 100), Math.max(4, area.y - 34));
    } else if (state.phase === "saved") {
      g.fillStyle = "rgb(8 9 16 / 0.72)";
      g.fillRect(0, 0, WIDTH, HEIGHT);
      const scale = Math.min(520 / area.w, 330 / area.h);
      const [w, h] = [area.w * scale, area.h * scale];
      const view = { x: (WIDTH - w) / 2, y: 34 + (330 - h) / 2, w, h };
      const elapsed = calm ? 0 : (performance.now() - state.since) / 1000;
      inside(g, view, 8, scale, () => {
        g.translate(-area.x, -area.y);
        drawScene(g, state.recording.at(elapsed), scene);
      });
      g.strokeStyle = "#ffffffb0";
      g.lineWidth = 1.5;
      g.beginPath();
      g.roundRect(view.x, view.y, w, h, 8);
      g.stroke();
    } else outline(g, area, PHASE_COLORS[state.phase]);
  }

  #pressFirst() {
    const state = this.#state;
    if (state.phase === "ready") {
      this.#clock = 0;
      this.#record(new Recording());
    } else if (state.phase === "paused") this.#record(state.recording);
    else if (state.phase === "recording") {
      this.#set({ phase: "paused", recording: state.recording });
    } else if (state.phase === "saved") this.#set({ phase: "ready" });
  }

  #pressSecond() {
    const state = this.#state;
    if (state.phase === "recording" || state.phase === "paused") this.#stop(state.recording);
    else {
      this.#area = SHOP;
      this.#set({ phase: "ready" });
    }
  }

  #record(recording: Recording) {
    recording.start(this.#clock);
    this.#set({ phase: "recording", recording });
  }

  #stop(recording: Recording) {
    this.#set({ phase: "saved", recording, since: performance.now() });
  }

  #set(state: State) {
    this.#state = state;
    this.#update();
  }

  #drag(down: PointerEvent) {
    const before = { state: this.#state, area: this.#area };
    if (down.button || !["ready", "saved"].includes(before.state.phase)) return;
    const { left, top, width, height } = this.canvas.getBoundingClientRect();
    const place = (event: PointerEvent): Point => [
      clamp(((event.clientX - left) / width) * WIDTH, 3, WIDTH - 3),
      clamp(((event.clientY - top) / height) * HEIGHT, 3, TASKBAR - 4),
    ];
    const start = place(down);
    const listening = new AbortController();
    const { signal } = listening;
    const finish = (keep: boolean) => {
      listening.abort();
      if (this.#state.phase !== "selecting") return;
      if (keep && isLargeEnough(this.#area)) this.#set({ phase: "ready" });
      else {
        this.#area = before.area;
        this.#set(before.state);
      }
    };
    const move = (event: PointerEvent) => {
      if (event.pointerId !== down.pointerId) return;
      const pointer = place(event);
      const distance = Math.hypot(pointer[0] - start[0], pointer[1] - start[1]);
      if (this.#state.phase !== "selecting" && distance < 8) return;
      this.#area = areaBetween(start, pointer);
      if (this.#state.phase === "selecting") this.#state = { phase: "selecting", pointer };
      else this.#set({ phase: "selecting", pointer });
    };
    window.addEventListener("pointermove", move, { signal });
    window.addEventListener("pointerup", () => finish(true), { signal });
    window.addEventListener("pointercancel", () => finish(false), { signal });
    window.addEventListener(
      "keydown",
      (event) => {
        if (event.key === "Escape") finish(false);
      },
      { signal },
    );
  }

  /** Puts the words, the colors and the place of the controls in the page. */
  #update() {
    const state = this.#state;
    const { phase } = state;
    const { again, close, hints } = this.#text;
    this.#bar.dataset["phase"] = phase;
    this.#hint.textContent = hints[phase];
    if (phase === "selecting") return;
    const [label, first, second] = {
      ready: ["Ready", "Play", "Cancel"],
      recording: ["Recording", "Pause", "Stop"],
      paused: ["Paused", "Play", "Stop"],
      saved: [dimensions(this.#area), again, close],
    }[phase] as [string, string, string];
    this.#label.textContent = label;
    this.#first.textContent = first;
    this.#second.textContent = second;
    if (phase === "ready") this.#time.textContent = "00:00";
    else this.#showTime(state.recording);
    this.#place();
  }

  #showTime(recording: Recording) {
    const { duration } = recording;
    const minutes = String(Math.floor(duration / 60)).padStart(2, "0");
    const seconds = String(Math.floor(duration % 60)).padStart(2, "0");
    const saved = this.#state.phase === "saved";
    const time = saved ? `${this.#seconds.format(duration)} s` : `${minutes}:${seconds}`;
    if (this.#time.textContent !== time) this.#time.textContent = time;
  }

  #place() {
    const stage = this.canvas.offsetWidth;
    const bar = { w: this.#bar.offsetWidth, h: this.#bar.offsetHeight };
    const { left, top } =
      this.#state.phase === "saved"
        ? { left: (stage - bar.w) / 2, top: (378 / WIDTH) * stage }
        : placeBar(this.#area, stage, bar);
    this.#bar.style.left = `${left}px`;
    this.#bar.style.top = `${top}px`;
  }
}
