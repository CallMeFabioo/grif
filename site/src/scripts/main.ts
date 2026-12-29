import { groupField } from "../demo/dither";
import { drawCrop, loaded, TRAM } from "../demo/scene";
import { Recorder } from "../demo/recorder";
import type { ClientText } from "../i18n/types";
import { fetchRelease, formatSize, isMac } from "./release";

const all = <T extends HTMLElement>(selector: string, root: ParentNode = document) => [
  ...root.querySelectorAll<T>(selector),
];

/** Something drawn on the page. It repaints while it is on the screen. */
interface Drawing {
  canvas: HTMLCanvasElement;
  paint: (time: number, calm: boolean) => void;
  visible: boolean;
  stale: boolean;
  /** Runs when the drawing enters or leaves the screen. */
  onSight?: () => void;
}

const clips = new Map<string, Promise<string | null>>();

/**
 * Gets a whole recording and gives its address in memory. Safari plays a video
 * from the network only if the server sends it in parts, and Cloudflare's
 * static assets don't. Without an answer, the first picture stays.
 */
function loadClip(address: string) {
  const known = clips.get(address);
  if (known) return known;
  const url = fetch(address)
    .then(async (response) => (response.ok ? URL.createObjectURL(await response.blob()) : null))
    .catch(() => null);
  clips.set(address, url);
  return url;
}

function start(text: ClientText) {
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const drawings: Drawing[] = [];
  const refresh = () => {
    for (const drawing of drawings) drawing.stale = true;
  };
  const watcher = new IntersectionObserver(
    (entries) => {
      for (const { target, isIntersecting } of entries) {
        const drawing = drawings.find(({ canvas }) => canvas === target);
        if (!drawing) continue;
        drawing.visible = isIntersecting;
        drawing.onSight?.();
      }
    },
    { rootMargin: "50px" },
  );
  const add = (canvas: HTMLCanvasElement, paint: Drawing["paint"]) => {
    const drawing: Drawing = { canvas, paint, visible: false, stale: true };
    drawings.push(drawing);
    watcher.observe(canvas);
    return drawing;
  };

  const sample = document.querySelector<HTMLCanvasElement>("[data-sample]");
  const play = document.querySelector<HTMLButtonElement>("[data-play]");
  const position = document.querySelector<HTMLElement>("[data-position]");
  if (sample && play && position) {
    const g = sample.getContext("2d")!;
    let elapsed = 0;
    let last = 0;
    let playing = false;
    const update = () => {
      play.ariaLabel = playing ? text.pauseSample : text.playSample;
      play.textContent = playing ? "Ⅱ" : "▶";
      position.textContent = "00:0" + Math.floor(elapsed);
      drawCrop(g, TRAM, elapsed);
    };
    play.disabled = true;
    void loaded.then(
      () => {
        play.disabled = false;
        update();
      },
      () => {
        play.hidden = true;
      },
    );
    play.onclick = () => {
      playing = !playing;
      last = performance.now() / 1000;
      update();
    };
    const drawing = add(sample, (time) => {
      if (!playing) return;
      elapsed += Math.min(0.1, time - last);
      last = time;
      if (elapsed >= 4) {
        elapsed = 0;
        playing = false;
      }
      update();
    });
    drawing.onSight = () => {
      last = performance.now() / 1000;
    };
  }

  const stage = document.querySelector<HTMLElement>("[data-recorder]");
  const recorder = stage && new Recorder(stage, text);
  if (recorder) add(recorder.canvas, () => recorder.draw());

  all("[data-group]").forEach((group, seed) => {
    const canvas = group.querySelector("canvas");
    const video = group.querySelector("video");
    const buttons = all<HTMLButtonElement>("[data-feature]", group);
    let chosen = buttons[0];
    if (!canvas || !video) return;
    const drawing = add(canvas, (time, calm) => groupField(canvas, calm ? 2 : time, seed));
    // Downloads a recording only when it is about to appear, and plays it only then.
    let loaded: string | undefined;
    const play = () => {
      const { clip, poster = "", still } = chosen?.dataset ?? {};
      if (!clip || !drawing.visible) return video.pause();
      if (loaded !== clip) {
        loaded = clip;
        video.poster = poster;
        video.removeAttribute("src");
        void loadClip(clip).then((url) => {
          if (!url || loaded !== clip) return;
          video.src = url;
          play();
        });
      }
      if (!video.src) return;
      if (motion.matches) {
        video.pause();
        video.currentTime = Number(still);
      } else void video.play().catch(() => {});
    };
    drawing.onSight = play;
    motion.addEventListener("change", play);
    for (const button of buttons) {
      button.addEventListener("click", () => {
        chosen = button;
        // The chosen recording starts from its beginning.
        if (video.src) video.currentTime = 0;
        play();
        for (const other of buttons) other.ariaPressed = String(other === button);
        const name = button.querySelector("b")?.textContent ?? "";
        canvas.ariaLabel = text.figure.replace("{name}", name);
      });
    }
  });

  let last = 0;
  const frame = (now: number) => {
    requestAnimationFrame(frame);
    if (now - last < 32) return;
    const seconds = Math.min(0.1, (now - last) / 1000);
    last = now;
    const calm = motion.matches;
    recorder?.advance(seconds);
    for (const drawing of drawings) {
      // The recorder answers to the visitor, so it repaints without motion too.
      const moving = !calm || drawing.canvas === recorder?.canvas || drawing.canvas === sample;
      if (!drawing.stale && !(moving && drawing.visible)) continue;
      drawing.stale = false;
      drawing.paint(now / 1000, calm);
    }
  };
  requestAnimationFrame(frame);

  motion.addEventListener("change", refresh);
  window.addEventListener("resize", refresh);
  void document.fonts.load('600 16px "Inter Variable"').then(refresh);
}

/** Offers the Mac version first on a Mac. */
function offerSystem() {
  const [first, second] = all<HTMLAnchorElement>("[data-offer]");
  if (!first || !second || !isMac(navigator.userAgent, navigator.maxTouchPoints)) return;
  const [name, other] = [first, second].map((link) => link.querySelector("span"));
  if (!name || !other) return;
  [name.textContent, other.textContent] = [other.textContent, name.textContent];
  [first.href, second.href] = [second.href, first.href];
}

/** Links straight to the files. Without an answer, the links open the release page. */
async function showRelease() {
  const release = await fetchRelease();
  if (!release) return;
  for (const label of all("[data-version]")) label.textContent = ` ${release.version}`;
  for (const link of all<HTMLAnchorElement>("[data-download]")) {
    const file = release.files[link.dataset["download"] as "windows" | "macos"];
    if (!file) continue;
    link.href = file.url;
    link.append(`, ${formatSize(file.size, document.documentElement.lang)}`);
  }
}

const data = document.getElementById("page-text")?.textContent;
if (data) start(JSON.parse(data) as ClientText);
offerSystem();
void showRelease();
