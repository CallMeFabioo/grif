// Takes the images shown when someone shares a link: the first screen without
// its controls, at the size social networks expect. Needs a built dist/.
import { chromium } from "@playwright/test";
import { join } from "node:path";

process.env["PORT"] = "4324";
await import("./serve.ts");

const browser = await chromium.launch({ channel: "chrome" });
const page = await browser.newPage({
  bypassCSP: true,
  reducedMotion: "reduce",
  viewport: { width: 1200, height: 630 },
});
// The picture has no version, so it doesn't need an answer from GitHub.
await page.route("https://api.github.com/**", (route) => route.abort());
for (const [name, path] of [
  ["pt", "/"],
  ["en", "/en/"],
]) {
  await page.goto(`http://localhost:4324${path}`);
  await page.addStyleTag({
    content:
      ".top nav, .top .language, .top .button, .actions, .bar, .rail, .tools, .themes, .guide { display: none !important } .hero-inner {padding:24px 0 40px} .screen {height:400px}",
  });
  await page.evaluate(() => document.fonts.ready);
  await page.locator(".themes").waitFor({ state: "attached" });
  await page.waitForFunction(
    () => !document.querySelector("[data-first]")?.hasAttribute("disabled"),
  );
  await page.screenshot({ path: join(import.meta.dirname, `../public/share-${name}.png`) });
}
await browser.close();
process.exit();
