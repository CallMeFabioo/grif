import { expect, test } from "./fixtures";

for (const path of ["/", "/en/"]) {
  test(`the full recorder is served directly at ${path}`, async ({ page }) => {
    const response = await page.goto(path);
    expect(response?.status()).toBe(200);
    expect(response?.request().redirectedFrom()).toBeNull();
    const policy = response?.headers()["content-security-policy"];
    expect(policy).toContain("wasm-unsafe-eval");
    expect(policy).toContain("media-src blob:");
    expect(policy).not.toContain("'unsafe-eval'");
    await expect(page.locator("[data-first]")).toBeEnabled();
    await expect(page.locator('a[href*="/demo"]')).toHaveCount(0);
    for (const suffix of ["demo", "demo/"]) {
      const old = await page.request.get(path + suffix, { maxRedirects: 0 });
      expect(old.status()).toBe(301);
      expect(old.headers()["location"]).toBe(path);
    }
  });
}

test("the sitemap only lists the two official URLs", async ({ request }) => {
  const xml = await (await request.get("/sitemap.xml")).text();
  expect([...xml.matchAll(/<loc>(.*?)<\/loc>/g)].map((match) => match[1])).toEqual([
    "https://grif.fabiodecarvalho.dev/",
    "https://grif.fabiodecarvalho.dev/en/",
  ]);
});
