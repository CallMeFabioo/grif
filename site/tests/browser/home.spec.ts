import { readFile } from "node:fs/promises";
import { expect, FILES, test } from "./fixtures";

test("changes the landscape without autoplay, moves the crop and follows the language link", async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  const response = await page.goto("/");
  expect(response?.headers()["content-security-policy"]).toContain("'wasm-unsafe-eval'");
  await expect(page.getByRole("button", { name: "Animar cena" })).toBeVisible();
  const pixels = () => page.locator("canvas").evaluate((c: HTMLCanvasElement) => c.toDataURL());
  const sunset = await pixels();
  await page.getByRole("button", { name: "Aurora" }).click();
  const aurora = await pixels();
  expect(aurora !== sunset).toBe(true);
  await page.getByRole("button", { name: "Luar" }).click();
  expect((await pixels()) !== aurora).toBe(true);
  const area = page.locator(".area");
  const initial = (await area.boundingBox())!;
  await area.press("Shift+ArrowLeft");
  expect((await area.boundingBox())!.x).toBeLessThan(initial.x);
  await area.press("Home");
  expect((await area.boundingBox())!.x).toBeCloseTo(initial.x);
  await expect(page.locator("[data-os=windows]")).toHaveAttribute(
    "href",
    FILES + "Grif-1.2.3-windows-x64-setup.exe",
  );
  await page.getByRole("link", { name: "English" }).click();
  await expect(page.getByRole("button", { name: "Record 3 s" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Português" })).toHaveAttribute("href", "/");
  const demo = await page.request.get("/demo/");
  const policy = demo.headers()["content-security-policy"];
  expect(policy).toContain("wasm-unsafe-eval");
  expect(policy).toContain("media-src blob:");
  expect(policy).not.toContain("'unsafe-eval'");
});

test("records only the chosen area and downloads three seconds of moving pixels", async ({
  page,
}) => {
  await page.goto("/");
  const record = page.getByRole("button", { name: "Gravar 3 s" });
  await record.click();
  await page.getByRole("button", { name: /Cancelar/ }).click();
  const area = page.locator(".area");
  const bounds = (await area.boundingBox())!;
  await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
  await page.mouse.down();
  await page.mouse.move(bounds.x + bounds.width / 2 - 18, bounds.y + bounds.height / 2 - 20, {
    steps: 4,
  });
  await page.mouse.up();
  expect((await area.boundingBox())!.x).toBeLessThan(bounds.x - 12);
  const size = await page.locator("canvas").evaluate((c: HTMLCanvasElement) => {
    const a = document.querySelector(".area")!.getBoundingClientRect();
    return [
      Math.round((a.width * c.width) / c.clientWidth),
      Math.round((a.height * c.height) / c.clientHeight),
    ];
  });
  await record.click();
  await expect(page.getByRole("dialog")).toBeVisible({ timeout: 12000 });
  const pending = page.waitForEvent("download");
  await page.getByRole("link", { name: "Baixar GIF" }).click();
  const data = await readFile(await (await pending).path());
  expect([data.readUInt16LE(6), data.readUInt16LE(8)]).toEqual(size);
  const decoded = await page.evaluate(async (encoded) => {
    const decoder = new ImageDecoder({
      data: Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0)),
      type: "image/gif",
    });
    await decoder.tracks.ready;
    const count = decoder.tracks.selectedTrack!.frameCount;
    let duration = 0;
    const pictures = new Set<string>();
    const canvas = document.createElement("canvas");
    canvas.width = 96;
    canvas.height = 60;
    const ctx = canvas.getContext("2d")!;
    for (let i = 0; i < count; i++) {
      const { image } = await decoder.decode({ frameIndex: i });
      duration += image.duration!;
      ctx.drawImage(image, 0, 0, 96, 60);
      pictures.add(canvas.toDataURL());
      image.close();
    }
    decoder.close();
    return { count, duration, unique: pictures.size };
  }, data.toString("base64"));
  expect(decoded).toEqual({ count: 30, duration: 3000000, unique: 30 });
  await page.getByRole("button", { name: "Voltar" }).click();
  await expect(record).toBeEnabled();
});

test("both download links survive a missing WebAssembly module", async ({ page }) => {
  await page.route("**/*.wasm", (route) =>
    route.fulfill({ contentType: "application/wasm", body: "invalid" }),
  );
  await page.goto("/");
  await expect(page.getByRole("status")).toContainText("animação não carregou");
  await expect(page.getByRole("button", { name: "Gravar 3 s" })).toBeHidden();
  await expect(page.locator("[data-os=macos]")).toHaveAttribute(
    "href",
    FILES + "Grif-1.2.3-macos-arm64.dmg",
  );
  await expect(page.locator("[data-os=windows]")).toBeVisible();
});

for (const [path, link] of [
  ["/", "Conheça o Grif"],
  ["/en/", "Explore Grif"],
] as const) {
  test(`opens the full demo and returns to ${path} through the logo`, async ({ page }) => {
    await page.goto(path);
    await expect(page.locator("link[rel=canonical]")).toHaveAttribute(
      "href",
      "https://grif.fabiodecarvalho.dev" + path,
    );
    await page.getByRole("link", { name: link }).click();
    await expect(page).toHaveURL(new URL(path + "demo/", page.url()).href);
    await expect(page.locator("[data-recorder] canvas")).toBeVisible();
    await page.locator(".brand").click();
    await expect(page).toHaveURL(new URL(path, page.url()).href);
    await expect(page.locator("#record")).toBeVisible();
  });
}
