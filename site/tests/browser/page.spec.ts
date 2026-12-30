import { answer, expect, FILES, test } from "./fixtures";

const PAGES = [
  { path: "/demo/", lang: "pt-BR", other: "English", title: "Da tela para a conversa." },
  { path: "/en/demo/", lang: "en", other: "Português", title: "From screen to chat." },
];
const LATEST_PAGE = "https://github.com/CallMeFabioo/grif/releases/latest";

for (const { path, lang, other, title } of PAGES) {
  test.describe(path, () => {
    test("describes itself to search engines and social networks", async ({ page, request }) => {
      await page.goto(path);
      await expect(page.locator("html")).toHaveAttribute("lang", lang);
      await expect(page.getByRole("heading", { level: 1 })).toHaveText(title);
      const address = `https://grif.fabiodecarvalho.dev${path}`;
      await expect(page.locator("link[rel=canonical]")).toHaveAttribute("href", address);
      await expect(page.locator("link[rel=alternate]")).toHaveCount(3);
      const image = await page.locator("meta[property='og:image']").getAttribute("content");
      const picture = await request.get(new URL(image ?? "").pathname);
      expect(picture.headers()["content-type"]).toBe("image/png");
      const schema = await page.locator("script[type='application/ld+json']").textContent();
      expect(JSON.parse(schema ?? "")).toMatchObject({ name: "Grif", url: address });
    });

    test("links to the other language and back", async ({ page }) => {
      await page.goto(path);
      await page.getByRole("link", { name: other }).click();
      await expect(page.locator("html")).not.toHaveAttribute("lang", lang);
      await page.locator(".language").click();
      await expect(page.locator("html")).toHaveAttribute("lang", lang);
    });

    test("every link inside the page has a target", async ({ page }) => {
      await page.goto(path);
      const missing = await page
        .locator("a[href^='#']")
        .evaluateAll((links) =>
          links
            .map((link) => link.getAttribute("href") ?? "")
            .filter((href) => !document.querySelector(href)),
        );
      expect(missing).toEqual([]);
    });

    test("fits every width", async ({ page }) => {
      await page.goto(path);
      for (const width of [320, 390, 768, 961, 1280, 1920]) {
        await page.setViewportSize({ width, height: 800 });
        const extra = await page.evaluate(
          () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
        );
        expect(extra, `at ${width} px`).toBe(0);
      }
    });
  });
}

test("the downloads lead to the files of the latest version", async ({ page }) => {
  await page.goto("/demo/");
  await expect(page.getByRole("heading", { name: "Baixe o Grif 1.2.3" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Baixar .exe, 3,4 MB" })).toHaveAttribute(
    "href",
    `${FILES}Grif-1.2.3-windows-x64-setup.exe`,
  );
  await expect(page.getByRole("link", { name: "Baixar .dmg, 2,1 MB" })).toHaveAttribute(
    "href",
    `${FILES}Grif-1.2.3-macos-arm64.dmg`,
  );
});

test("without an answer from GitHub, the downloads open the release page", async ({ page }) => {
  await answer(page, 403);
  const answered = page.waitForResponse(/api\.github\.com/);
  await page.goto("/demo/");
  await answered;
  await expect(page.getByRole("heading", { name: "Baixe o Grif", exact: true })).toBeVisible();
  for (const name of ["Baixar .exe", "Baixar .dmg"]) {
    const link = page.getByRole("link", { name, exact: true });
    await expect(link).toHaveAttribute("href", LATEST_PAGE);
  }
});

test.describe("on a Mac", () => {
  test.use({ userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", hasTouch: false });
  test("offers the Mac version first", async ({ page }) => {
    await page.goto("/demo/");
    await expect(page.locator("[data-offer]").first()).toHaveText(/Baixar para\s+macOS/);
    await expect(page.locator("[data-offer]").first()).toHaveAttribute("href", /#macos$/);
    await expect(page.locator("[data-offer]").last()).toHaveText(/Versão para\s+Windows/);
  });
});

test("an unknown address gets a page in both languages", async ({ page }) => {
  page.on("console", () => {});
  const response = await page.request.get("/nothing-here");
  expect(response.status()).toBe(404);
  await page.goto("/404.html");
  await expect(page.getByRole("heading", { name: "Página não encontrada" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Page not found" })).toBeVisible();
});
