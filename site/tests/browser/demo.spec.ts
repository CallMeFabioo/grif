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
  await page.goto("/");
  await button(page, "Play").click();
  await expect(hint(page)).toContainText("Gravando");
  await expect(time(page)).toHaveText("00:01");
  await button(page, "Pause").click();
  const paused = await time(page).textContent();
  await page.waitForTimeout(1200);
  await expect(time(page)).toHaveText(paused ?? "");
  await button(page, "Play").click();
  await expect(time(page)).toHaveText("00:02");
  await button(page, "Stop").click();
  await expect(time(page)).toHaveText(/^[23],\d s$/);
  await expect(page.locator("[data-label]")).toHaveText("400 × 312");
  await button(page, "De novo").click();
  await expect(time(page)).toHaveText("00:00");
  await expect(button(page, "Play")).toBeVisible();
});

test("a drag chooses another area", async ({ page }) => {
  await page.goto("/");
  await drag(page, [0.9, 0.7], [0.6, 0.15], false);
  await expect(hint(page)).toHaveText("Solte para confirmar a área.");
  await expect(page.locator("[data-bar]")).toBeHidden();
  await page.mouse.up();
  await button(page, "Play").click();
  await button(page, "Stop").click();
  await expect(page.locator("[data-label]")).toHaveText(/^21[5-7] × 26[3-5]$/);
});

test("Esc and a small drag keep the area", async ({ page }) => {
  await page.goto("/");
  await drag(page, [0.9, 0.7], [0.6, 0.15], false);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await drag(page, [0.8, 0.3], [0.83, 0.33]);
  await expect(hint(page)).toHaveText("Clique em Play ou arraste outra área.");
  await button(page, "Play").click();
  await button(page, "Stop").click();
  await expect(page.locator("[data-label]")).toHaveText("400 × 312");
});

test("the controls stay on the stage and don't cover each other", async ({ page }) => {
  await page.goto("/");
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

test("a recording downloads and plays only when it is needed", async ({ page }) => {
  const requests: string[] = [];
  page.on("request", (request) => requests.push(request.url()));
  const asked = (clip: string) =>
    requests.filter((url) => url.includes(`/${clip}.`) && url.endsWith(".mp4")).length;
  await page.goto("/");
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
  await page.goto("/");
  for (const id of ["area", "mask", "zoom", "freeze", "recent"]) {
    await page.locator(`[data-feature=${id}]`).click();
    const video = page.locator(`[data-group]:has([data-feature=${id}]) video`);
    await expect(video, id).toBeInViewport({ ratio: 0.5 });
  }
});

test.describe("with reduced motion", () => {
  test.use({ contextOptions: { reducedMotion: "reduce" } });

  for (const { path, prefix } of [
    { path: "/", prefix: "Demonstração: " },
    { path: "/en/", prefix: "Demo: " },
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
    await page.goto("/");
    await page.waitForTimeout(500);
    const look = () =>
      Promise.all(["[data-field]", "[data-recorder] canvas"].map((name) => picture(page, name)));
    const before = await look();
    await page.waitForTimeout(500);
    expect(await look()).toEqual(before);
    await button(page, "Play").click();
    await expect(time(page)).toHaveText("00:01");
    expect((await look())[1]).not.toBe(before[1]);
  });
});
