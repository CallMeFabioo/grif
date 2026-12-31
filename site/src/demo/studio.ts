import type { ClientText } from "../i18n/types";
import { example, type Clip } from "./clip";
import { downloadGif, outputSize } from "./export";
import { loaded } from "./scene";
import { clamp } from "./draw";

const get = <T extends HTMLElement = HTMLElement>(selector: string) =>
  document.querySelector<T>(selector)!;
const button = (selector: string) => get<HTMLButtonElement>(selector);
const canvas = (selector: string) => get<HTMLCanvasElement>(selector);

export function setupStudio(text: ClientText, onEdit: () => void) {
  const sample = canvas("[data-sample]");
  const strip = canvas("[data-strip]");
  const first = get<HTMLInputElement>("[data-from]");
  const end = get<HTMLInputElement>("[data-to]");
  const timeline = get(".timeline");
  const play = button("[data-play]");
  const save = button("[data-export]");
  const restore = button("[data-restore]");
  const speeds = document.querySelectorAll<HTMLButtonElement>("[data-rate]");
  const source = get("[data-source]");
  const position = get("[data-position]");
  const format = new Intl.NumberFormat(document.documentElement.lang, { maximumFractionDigits: 2 });
  const seconds = (value: number) => format.format(value) + " s";
  const attach = button("[data-attach]");
  const thumb = canvas("[data-attach] canvas");
  const drop = get("[data-drop]");
  const bubble = get(".bubble");
  const message = canvas(".bubble canvas");
  const replay = button("[data-chat-play]");
  const calm = matchMedia("(prefers-reduced-motion: reduce)");
  let clip = example();
  let playing = false;
  let sent = false;
  let looping = false;
  let elapsed = 0;
  let chatElapsed = 0;
  let ready = false;

  const setPlay = (control: HTMLButtonElement, active: boolean) => {
    control.ariaLabel = active ? text.pauseSample : text.playSample;
    control.toggleAttribute("data-playing", active);
  };
  function show(frame: number) {
    clip.draw(sample.getContext("2d")!, frame);
    position.textContent =
      format.format((frame - clip.first) / 10 / clip.speed) + " / " + seconds(clip.duration);
    timeline.style.setProperty(
      "--head",
      ((frame - clip.first) / (clip.end - clip.first)) * 100 + "%",
    );
  }

  function showMessage(visible: boolean) {
    sent = visible;
    looping = sent && !calm.matches;
    chatElapsed = 0;
    bubble.hidden = !sent;
    get(".target").hidden = sent;
    get(".local span").hidden = !sent;
    setPlay(replay, looping);
    if (sent) clip.draw(message.getContext("2d")!, clip.first);
  }

  function update(frame: number, edited = true) {
    playing = false;
    elapsed = (frame - clip.first) / 10 / clip.speed;
    setPlay(play, false);
    first.value = String(clip.first);
    end.value = String(clip.end);
    first.ariaValueText = get("[data-start]").textContent = seconds(clip.first / 10);
    end.ariaValueText = get("[data-end]").textContent = seconds(clip.end / 10);
    timeline.style.setProperty("--start", (clip.first / clip.frames) * 100 + "%");
    timeline.style.setProperty("--end", (clip.end / clip.frames) * 100 + "%");
    for (const speed of speeds)
      speed.ariaPressed = String(Number(speed.dataset["rate"]) === clip.speed);
    show(frame);
    clip.draw(thumb.getContext("2d")!, clip.first);
    showMessage(false);
    if (edited) onEdit();
  }

  function open(next: Clip, own = true) {
    clip = next;
    if (own) source.textContent = source.dataset["own"]!;
    const size = outputSize(clip.area);
    for (const view of [sample, message, thumb]) {
      view.width = size.width;
      view.height = size.height;
    }
    first.max = end.max = String(clip.frames);
    first.disabled = end.disabled = clip.frames < 2;
    const film = strip.getContext("2d")!;
    for (let i = 0; i < 8; i++) {
      clip.draw(thumb.getContext("2d")!, Math.floor((clip.frames * i) / 8));
      film.drawImage(thumb, i * 90, 0, 89, 84);
    }
    update(clip.first, false);
  }
  function trim(handle: HTMLInputElement, value: number) {
    if (handle === first) clip.first = clamp(value, 0, clip.end - 1);
    else clip.end = clamp(value, clip.first + 1, clip.frames);
    update(handle === first ? clip.first : clip.end - 1);
  }
  for (const handle of [first, end]) handle.oninput = () => trim(handle, handle.valueAsNumber);
  timeline.onpointerdown = (event) => {
    if (!ready || event.target instanceof HTMLInputElement) return;
    const box = strip.getBoundingClientRect();
    const frame = Math.round(((event.clientX - box.left) / box.width) * clip.frames);
    playing = false;
    setPlay(play, false);
    const selected = clamp(frame, clip.first, clip.end - 1);
    elapsed = (selected - clip.first) / 10 / clip.speed;
    show(selected);
  };
  restore.onclick = () => {
    clip.first = 0;
    clip.end = clip.frames;
    clip.speed = 1;
    update(0);
  };
  for (const speed of speeds)
    speed.onclick = () => {
      clip.speed = Number(speed.dataset["rate"]);
      update(clip.first);
    };
  play.onclick = () => {
    if (!playing && elapsed >= clip.duration - 0.1 / clip.speed) elapsed = 0;
    playing = !playing;
    setPlay(play, playing);
  };
  save.onclick = async () => {
    const label = save.textContent;
    const error = get("[data-error]");
    error.textContent = "";
    save.disabled = true;
    save.textContent = text.busy;
    try {
      await downloadGif(clip, get("[data-attach] span").textContent!);
    } catch {
      error.textContent = text.error;
    } finally {
      save.textContent = label;
      save.disabled = false;
    }
  };
  function send() {
    showMessage(true);
    drop.scrollIntoView({ block: "nearest", behavior: calm.matches ? "instant" : "smooth" });
  }
  button("[data-remove]").onclick = () => {
    showMessage(false);
    attach.focus({ preventScroll: true });
  };
  replay.onclick = () => {
    looping = !looping;
    setPlay(replay, looping);
  };
  calm.onchange = () => {
    if (calm.matches) {
      looping = false;
      setPlay(replay, false);
    }
  };
  let moved = false;
  attach.onclick = (event) => {
    if (!moved || event.detail === 0) send();
  };
  attach.onpointerdown = (down) => {
    if (down.button || !down.isPrimary) return;
    moved = false;
    attach.setPointerCapture(down.pointerId);
    const inside = (e: PointerEvent) => {
      const box = drop.getBoundingClientRect();
      return (
        e.clientX >= box.left &&
        e.clientX <= box.right &&
        e.clientY >= box.top &&
        e.clientY <= box.bottom
      );
    };
    attach.onpointermove = (e) => {
      if (e.pointerId !== down.pointerId) return;
      const x = e.clientX - down.clientX,
        y = e.clientY - down.clientY;
      if (!moved && Math.hypot(x, y) < 6) return;
      moved = true;
      attach.style.transform = `translate(${x}px,${y}px) rotate(-6deg)`;
      drop.classList.toggle("over", inside(e));
    };
    attach.onpointerup = (e) => {
      if (moved && inside(e)) send();
    };
    attach.onlostpointercapture = () => {
      attach.onpointermove = null;
      attach.onpointerup = null;
      attach.style.transform = "";
      drop.classList.remove("over");
    };
  };

  const controls = document.querySelectorAll<HTMLButtonElement | HTMLInputElement>(
    "#editor button,#editor input,[data-attach]",
  );
  for (const control of controls) control.disabled = true;
  void loaded.then(
    () => {
      ready = true;
      for (const control of controls) control.disabled = false;
      open(clip, false);
    },
    () => {
      get("[data-error]").textContent = text.error;
    },
  );
  let lastFrame = -1,
    lastMessage = -1;
  return {
    open,
    sample,
    message,
    advance(dt: number, visible: boolean, chatVisible: boolean) {
      if (playing && visible) {
        elapsed += dt;
        const frame = clip.frameAt(elapsed);
        if (frame !== lastFrame) {
          show(frame);
          lastFrame = frame;
        }
      }
      if (sent && looping && chatVisible) {
        chatElapsed += dt;
        const frame = clip.frameAt(chatElapsed);
        if (frame !== lastMessage) {
          clip.draw(message.getContext("2d")!, frame);
          lastMessage = frame;
        }
      }
    },
  };
}
