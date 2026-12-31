import { landscapes } from "../demo/journey";
import { setupStudio } from "../demo/studio";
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

function confetti(diamond: HTMLElement) {
  diamond.replaceChildren();
  const count = 28;
  for (let i = 0; i < count; i++) {
    const piece = document.createElement("i");
    diamond.append(piece);
    const angle = ((i + Math.random()) * 2 * Math.PI) / count;
    const speed = 100 + Math.random() * 180;
    const vx = Math.cos(angle) * speed;
    const vy = Math.sin(angle) * speed - 150;
    const lifetime = 0.72 + Math.random() * 0.46;
    const phase = Math.random() * Math.PI * 2;
    const spin = (Math.random() < 0.5 ? -1 : 1) * (180 + Math.random() * 450);

    // Air drag slows the initial burst. Gravity takes over as the paper flutters down.
    const frames = Array.from({ length: 21 }, (_, step) => {
      const progress = step / 20;
      const t = progress * lifetime;
      const travel = (1 - Math.exp(-4 * t)) / 4;
      const flutter = Math.sin(phase + 13 * t) * 7 * progress;
      const x = vx * travel + flutter;
      const y = vy * travel + 155 * (t - travel);
      const turn = phase + t * (10 + (i % 7));
      return {
        transform: `translate(${x}px, ${y}px) rotate(${spin * t}deg) rotateX(${turn}rad)`,
        opacity: Math.min(1, (1 - progress) * 4),
      };
    });
    const flight = piece.animate(frames, { duration: lifetime * 1000 });
    flight.onfinish = () => piece.remove();
  }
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

  const studio = setupStudio(text, () => recorder.edited());
  const recorder = new Recorder(
    document.querySelector<HTMLElement>("[data-recorder]")!,
    text,
    studio.open,
  );
  add(recorder.canvas, () => recorder.draw());
  const samples = new Set<Element>();
  const watchPlayback = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (isIntersecting) samples.add(target);
      else samples.delete(target);
    }
  });
  watchPlayback.observe(studio.sample);
  watchPlayback.observe(studio.message);

  function landscape(canvas: HTMLCanvasElement) {
    const drawing = add(canvas, () => {});
    void landscapes.then((renderer) => {
      if (!renderer) {
        if (canvas.classList.contains("panorama")) canvas.hidden = true;
        return;
      }
      const paint = renderer.create(canvas, canvas.dataset["landscape"]!);
      drawing.paint = (time, calm) => paint(calm ? 2 : time, calm);
      drawing.stale = true;
    });
    return drawing;
  }
  all<HTMLCanvasElement>(".panorama").forEach(landscape);

  all("[data-group]").forEach((group) => {
    const canvas = group.querySelector("canvas");
    const video = group.querySelector("video");
    const buttons = all<HTMLButtonElement>("[data-feature]", group);
    let chosen = buttons[0];
    if (!canvas || !video) return;
    const drawing = landscape(canvas);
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
        if (!motion.matches) confetti(button.querySelector<HTMLElement>(".diamond")!);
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
    recorder.advance(seconds);
    studio.advance(seconds, samples.has(studio.sample), samples.has(studio.message));
    for (const drawing of drawings) {
      // The recorder answers to the visitor, so it repaints without motion too.
      const moving = !calm || drawing.canvas === recorder.canvas;
      if (!drawing.visible || (!drawing.stale && !moving)) continue;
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
  const mac = isMac(navigator.userAgent, navigator.maxTouchPoints);
  const id = mac ? "macos" : navigator.userAgent.includes("Windows") ? "windows" : null;
  const card = id && document.getElementById(id);
  if (card) {
    card.classList.add("preferred");
    card.parentElement?.prepend(card);
  }
  if (!first || !second || !mac) return;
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
