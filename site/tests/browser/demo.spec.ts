import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const hint = (page: Page) => page.locator("[data-hint]");
const time = (page: Page) => page.locator("[data-time]");
const stage = (page: Page) => page.locator("[data-recorder] canvas");

/** Drags on the stage, between places from 0,0 to 1,1. */
async function drag(page: Page, from: [number, number], to: [number, number], release = true) {
  await stage(page).scrollIntoViewIfNeeded();
  const box = await stage(page).boundingBox();
  if (!box) throw new Error("The stage has no size");
  const place = ([x, y]: [number, number]) =>
    [box.x + x * box.width, box.y + y * box.height] as const;
  await page.mouse.move(...place(from));
  await page.mouse.down();
  await page.mouse.move(...place(to), { steps: 5 });
  if (release) await page.mouse.up();
}

/** A number that changes when the picture does. */
const picture = (page: Page, selector: string) =>
  page.locator(selector).evaluate((canvas: HTMLCanvasElement) => {
    // Chrome warns about repeated reads of one canvas, so each read uses a copy.
    const { width, height } = canvas;
    const copy = new OffscreenCanvas(width, height).getContext("2d")!;
    copy.drawImage(canvas, 0, 0);
    const { data } = copy.getImageData(0, 0, width, height);
    let sum = 0;
    for (let i = 0; i < data.length; i += 4) sum = (sum * 31 + data[i]! + data[i + 1]!) | 0;
    return sum;
  });

test("records, pauses, continues and shows the recording", async ({ page }) => {
  await page.goto("/demo/");
  await button(page, "Gravar").click();
  await expect(hint(page)).toContainText("Gravando");
  await expect(time(page)).toHaveText("00:01");
  await button(page, "Pausar").click();
  const paused = await time(page).textContent();
  await page.waitForTimeout(1200);
  await expect(time(page)).toHaveText(paused ?? "");
  await button(page, "Continuar").click();
  await expect(time(page)).toHaveText("00:02");
  await button(page, "Parar").click();
  await expect(time(page)).toHaveText(/^[23],\d s$/);
  await expect(page.locator("[data-label]")).toHaveText("466 × 256");
  await page.locator("[data-speed]").selectOption("2");
  const pending = page.waitForEvent("download");
  await button(page, "Baixar GIF").click();
  const download = await pending;
  const gif = await readFile(await download.path());
  expect(gif.subarray(0, 6).toString()).toBe("GIF89a");
  expect([gif.readUInt16LE(6), gif.readUInt16LE(8)]).toEqual([466, 256]);
  const frames = await page.evaluate(async (encoded) => {
    const data = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
    const decoder = new ImageDecoder({ data, type: "image/gif" });
    await decoder.completed;
    const { image } = await decoder.decode({ frameIndex: 1 });
    return { count: decoder.tracks.selectedTrack?.frameCount, delay: image.duration };
  }, gif.toString("base64"));
  expect(frames.delay).toBe(50000);
  expect(frames.count).toBeGreaterThanOrEqual(20);
  expect(frames.count).toBeLessThan(35);
  await button(page, "De novo").click();
  await expect(time(page)).toHaveText("00:00");
  await expect(button(page, "Gravar")).toBeVisible();
});

test("a drag chooses another area", async ({ page, isMobile }) => {
  if (!isMobile) await page.setViewportSize({ width: 1920, height: 930 });
  await page.goto("/demo/");
  await drag(page, [0.97, 0.1], [0.67, 0.65], false);
  await expect(hint(page)).toHaveText("Solte para confirmar a área.");
  await expect(page.locator("[data-bar]")).toBeHidden();
  await page.mouse.up();
  await button(page, "Gravar").click();
  await button(page, "Parar").click();
  const { width, height } = await stage(page).evaluate((canvas: HTMLCanvasElement) => ({
    width: canvas.width,
    height: canvas.height,
  }));
  const dimensions = (await page.locator("[data-label]").innerText()).split(" × ").map(Number);
  expect(Math.abs(dimensions[0]! - width * 0.3)).toBeLessThan(2);
  expect(Math.abs(dimensions[1]! - height * 0.55)).toBeLessThan(2);
});

test("Esc and a small drag keep the area", async ({ page }) => {
  await page.goto("/demo/");
  await drag(page, [0.97, 0.1], [0.67, 0.65], false);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await drag(page, [0.1, 0.1], [0.13, 0.13]);
  await expect(hint(page)).toContainText("Arraste a moldura");
  await button(page, "Gravar").click();
  await button(page, "Parar").click();
  await expect(page.locator("[data-label]")).toHaveText("466 × 256");
});

test("recording and download controls fit the initial viewport without scrolling", async ({
  page,
  isMobile,
}) => {
  const sizes = isMobile
    ? ([
        [375, 667],
        [390, 780],
      ] as const)
    : ([
        [1920, 930],
        [1366, 650],
        [1536, 730],
        [2560, 1080],
      ] as const);
  const bar = page.locator("[data-bar]");
  for (const [width, height] of sizes) {
    await page.setViewportSize({ width, height });
    await page.goto("/demo/");
    await page.evaluate(() => document.fonts.ready);
    await expect(button(page, "Gravar")).toBeEnabled();
    await expect(bar).toBeInViewport({ ratio: 1 });
    await button(page, "Gravar").click();
    await button(page, "Parar").click();
    await expect(button(page, "Baixar GIF")).toBeVisible();
    await expect(bar).toBeInViewport({ ratio: 1 });
    expect(await page.evaluate(() => window.scrollY)).toBe(0);
  }
});

test("the controls stay on the stage and don't cover each other", async ({ page }) => {
  await page.goto("/demo/");
  for (const width of [320, 390, 768, 961, 1280]) {
    await page.setViewportSize({ width, height: 800 });
    await expect(async () => {
      const [bar, box] = await Promise.all([
        page.locator("[data-bar]").boundingBox(),
        stage(page).boundingBox(),
      ]);
      if (!bar || !box) throw new Error("Not on the page");
      expect(bar.x).toBeGreaterThanOrEqual(box.x);
      expect(bar.x + bar.width).toBeLessThanOrEqual(box.x + box.width);
      expect(bar.y + bar.height).toBeLessThanOrEqual(box.y + box.height + 1);
    }, `at ${width} px`).toPass({ timeout: 3000 });
  }
});

test("moves and resizes the crop, then restores the original area", async ({ page }) => {
  await page.goto("/demo/");
  await expect(button(page, "Gravar")).toBeEnabled();
  const frame = page.locator(".selection");
  // Scrolling the stage into view changes viewport coordinates.
  const bounds = () =>
    frame.evaluate((box: HTMLElement) => ({
      x: box.offsetLeft,
      y: box.offsetTop,
      width: box.offsetWidth,
      height: box.offsetHeight,
    }));
  const before = await bounds();
  await drag(page, [0.5, 0.5], [0.5, 0.38]);
  const after = await bounds();
  expect(after.y).toBeLessThan(before.y - 20);
  expect(after.width).toBeCloseTo(before.width);
  await stage(page).press("Shift+ArrowLeft");
  await expect(page.locator("[data-label]")).toHaveText("458 × 256");
  await button(page, "Redefinir").click();
  await expect(page.locator("[data-label]")).toHaveText("466 × 256");
  expect(await bounds()).toEqual(before);
});

test("a recording downloads and plays only when it is needed", async ({ page }) => {
  const requests: string[] = [];
  page.on("request", (request) => requests.push(request.url()));
  const asked = (clip: string) =>
    requests.filter((url) => url.includes(`/${clip}.`) && url.endsWith(".mp4")).length;
  await page.goto("/demo/");
  await page.waitForTimeout(500);
  expect(asked("trim-pt")).toBe(0);
  const video = page.locator("[data-group=edit] video");
  const state = () =>
    video.evaluate((clip: HTMLVideoElement) => ({
      paused: clip.paused,
      time: clip.currentTime,
      source: clip.src,
    }));
  await video.scrollIntoViewIfNeeded();
  await expect.poll(async () => (await state()).time).toBeGreaterThan(0.3);
  const trim = (await state()).source;
  expect(asked("speed-pt")).toBe(0);
  await page.locator("[data-feature=speed]").click();
  await expect.poll(async () => (await state()).time).toBeGreaterThan(0.3);
  expect((await state()).source).not.toBe(trim);
  await page.locator("[data-feature=trim]").click();
  await expect.poll(async () => (await state()).source).toBe(trim);
  expect([asked("trim-pt"), asked("speed-pt")]).toEqual([1, 1]);
  await page.evaluate(() => window.scrollTo({ top: 0, behavior: "instant" }));
  await expect.poll(async () => (await state()).paused).toBe(true);
});

test("the recording stays in sight of every feature", async ({ page }) => {
  await page.goto("/demo/");
  for (const id of ["area", "mask", "zoom", "freeze", "recent"]) {
    await page.locator(`[data-feature=${id}]`).click();
    const video = page.locator(`[data-group]:has([data-feature=${id}]) video`);
    await expect(video, id).toBeInViewport({ ratio: 0.5 });
  }
});

test.describe("with reduced motion", () => {
  test.use({ contextOptions: { reducedMotion: "reduce" } });

  for (const { path, prefix } of [
    { path: "/demo/", prefix: "Demonstração: " },
    { path: "/en/demo/", prefix: "Demo: " },
  ]) {
    test(`every feature at ${path} has its own recording`, async ({ page }) => {
      await page.goto(path);
      const seen = new Set<string>();
      const features = page.locator("[data-feature]");
      await expect(features).toHaveCount(16);
      for (const feature of await features.all()) {
        const id = await feature.getAttribute("data-feature");
        const group = page.locator(`[data-group]:has([data-feature=${id}])`);
        const video = group.locator("video");
        await feature.click();
        await expect(feature).toHaveAttribute("aria-pressed", "true");
        const name = await feature.locator("b").textContent();
        await expect(group.locator("canvas")).toHaveAttribute("aria-label", `${prefix}${name}`);
        const still = Number(await feature.getAttribute("data-still"));
        await expect
          .poll(() =>
            video.evaluate((clip: HTMLVideoElement) => clip.readyState === 4 && clip.currentTime),
          )
          .toBe(still);
        const { paused, duration, source } = await video.evaluate((clip: HTMLVideoElement) => ({
          paused: clip.paused,
          duration: clip.duration,
          source: clip.src,
        }));
        expect(paused).toBe(true);
        expect(still).toBeLessThan(duration);
        seen.add(source);
      }
      expect(seen.size).toBe(16);
    });
  }

  test("nothing moves until the visitor records", async ({ page }) => {
    await page.goto("/demo/");
    await page.waitForTimeout(500);
    const look = () =>
      Promise.all(["[data-sample]", "[data-recorder] canvas"].map((name) => picture(page, name)));
    await expect.poll(look).not.toContain(0);
    const before = await look();
    await page.waitForTimeout(500);
    expect(await look()).toEqual(before);
    await button(page, "Gravar").click();
    await expect(time(page)).toHaveText("00:01");
    expect((await look())[1]).not.toBe(before[1]);
  });
});

test("the cabin stays still until the visitor allows motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/demo/");
  const cabin = '[data-landscape="cabin"]';
  await page.locator(cabin).scrollIntoViewIfNeeded();
  const frame = () => picture(page, cabin);
  await expect.poll(frame).not.toBe(0);
  const still = await frame();
  await page.waitForTimeout(400);
  expect(await frame()).toBe(still);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await expect.poll(frame).not.toBe(still);
});

test("the tram recorder still works without WebAssembly", async ({ page }) => {
  await page.route("**/*.wasm", (route) =>
    route.fulfill({ contentType: "application/wasm", body: "invalid" }),
  );
  await page.goto("/demo/");
  await button(page, "Gravar").click();
  await expect(time(page)).toHaveText("00:01");
  await button(page, "Parar").click();
  await expect(button(page, "Baixar GIF")).toBeEnabled();
});

test("the tram inherits the home sky and changes even with a frozen clock", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await button(page, "Luar").click();
  await page.getByRole("link", { name: "Conheça o Grif" }).click();
  await expect(button(page, "Luar")).toHaveAttribute("aria-pressed", "true");
  const sky = () => picture(page, "[data-recorder] canvas");
  const moon = await sky();
  await button(page, "Aurora").click();
  const aurora = await sky();
  await button(page, "Pôr do sol").click();
  expect(new Set([moon, aurora, await sky()]).size).toBe(3);
  await button(page, "Aurora").click();
  expect(await sky()).toBe(aurora);
  await button(page, "Gravar").click();
  await expect(button(page, "Luar")).toBeDisabled();
  await button(page, "Parar").click();
  const clip = await picture(page, "[data-sample]");
  await button(page, "De novo").click();
  await button(page, "Luar").click();
  expect(await picture(page, "[data-sample]")).toBe(clip);
});
