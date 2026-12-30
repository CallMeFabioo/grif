import { readFile } from "node:fs/promises";
import { test, expect } from "./fixtures";

test("the timeline, chat and downloaded GIF use the same trimmed clip", async ({
  page,
  isMobile,
}) => {
  await page.goto("/demo/");
  const strip = page.locator("[data-strip]");
  await strip.scrollIntoViewIfNeeded();
  const box = await strip.boundingBox();
  if (!box) throw new Error("Missing film strip");
  const y = box.y + box.height / 2;
  for (const [from, to] of [
    [0, 0.25],
    [1, 0.75],
  ] as const) {
    await page.mouse.move(box.x + box.width * from, y);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * to, y, { steps: 5 });
    await page.mouse.up();
  }
  await expect(page.locator("[data-start]")).toHaveText("1 s");
  await expect(page.locator("[data-end]")).toHaveText("3 s");
  await page.locator('[data-rate="2"]').click();
  await expect(page.locator("[data-position]")).toHaveText("0 / 1 s");
  const pending = page.waitForEvent("download");
  await page.locator("[data-export]").click();
  const gif = await readFile(await (await pending).path());
  const info = await page.evaluate(async (encoded) => {
    const decoder = new ImageDecoder({
      type: "image/gif",
      data: Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0)),
    });
    await decoder.completed;
    const { image } = await decoder.decode({ frameIndex: 0 });
    return [decoder.tracks.selectedTrack?.frameCount, image.duration];
  }, gif.toString("base64"));
  expect(info).toEqual([20, 50000]);

  const file = page.locator("[data-attach]");
  if (isMobile) await file.tap();
  else {
    await page.locator("#chat").scrollIntoViewIfNeeded();
    await file.dragTo(page.locator("[data-drop]"));
  }
  await expect(page.locator(".bubble")).toBeVisible();
  await page.locator("[data-remove]").click();
  await expect(page.locator(".bubble")).toBeHidden();
  await page.locator("[data-restore]").click();
  await expect(page.locator("[data-position]")).toHaveText("0 / 4 s");
});

test("replay keeps the opaque mask when moving to the editor and chat", async ({ page }) => {
  await page.goto("/demo/");
  await page.locator('[data-tool="mask"]').click();
  const rect = await page.locator(".selection").boundingBox();
  if (!rect) throw new Error("Missing selection");
  await page.mouse.move(rect.x + rect.width * 0.4, rect.y + rect.height * 0.35);
  await page.mouse.down();
  await page.mouse.move(rect.x + rect.width * 0.62, rect.y + rect.height * 0.65, { steps: 4 });
  await page.mouse.up();
  await page.locator('[data-tool="replay"]').click();
  await expect(page.locator("[data-source]")).toHaveText("Sua gravação");
  await page.locator("[data-attach]").click();
  for (const view of ["[data-sample]", ".bubble canvas"]) {
    const pixel = await page
      .locator(view)
      .evaluate((c: HTMLCanvasElement) => [
        ...c.getContext("2d")!.getImageData(c.width / 2, c.height / 2, 1, 1).data,
      ]);
    expect(pixel).toEqual([16, 25, 55, 255]);
  }
});

test("the mascot reacts to capture without animating under reduced motion", async ({ page }) => {
  await page.goto("/demo/");
  const mascot = page.locator(".reaction .logo-art");
  await page.locator("[data-first]").click();
  await expect(mascot).toBeVisible();
  await expect(mascot).toHaveCSS("animation-name", /logo-recording/);
  await page.locator("[data-second]").click();
  await expect(mascot).toHaveCSS("animation-name", /logo-saved/);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(mascot).toHaveCSS("animation-name", "none");
  await expect(page.locator(".reaction .logo-eye").first()).toHaveCSS("animation-name", "none");
});
