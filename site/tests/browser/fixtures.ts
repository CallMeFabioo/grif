import { test as base, expect, type Page } from "@playwright/test";

const LATEST = "https://api.github.com/repos/CallMeFabioo/grif/releases/latest";
export const FILES = "https://github.com/CallMeFabioo/grif/releases/download/v1.2.3/";

const RELEASE = {
  tag_name: "v1.2.3",
  assets: [
    ["Grif-1.2.3-windows-x64-setup.exe", 3_448_215],
    ["Grif-1.2.3-macos-arm64.dmg", 2_050_541],
  ].map(([name, size]) => ({ name, size, browser_download_url: `${FILES}${name}` })),
};

export async function answer(page: Page, status: number, json: unknown = {}) {
  await page.route(LATEST, (route) =>
    route.fulfill({ status, json, headers: { "Access-Control-Allow-Origin": "*" } }),
  );
}

/** Every test fails on a script error or a blocked resource. */
export const test = base.extend<{ problems: string[] }>({
  problems: [
    async ({ page }, use) => {
      const problems: string[] = [];
      page.on("pageerror", (error) => problems.push(error.message));
      page.on("console", (message) => {
        // Chrome logs failed requests, and some tests need one.
        const expected = message.location().url === LATEST;
        if (["error", "warning"].includes(message.type()) && !expected) {
          problems.push(message.text());
        }
      });
      await answer(page, 200, RELEASE);
      await use(problems);
      expect(problems).toEqual([]);
    },
    { auto: true },
  ],
});

export { expect };
