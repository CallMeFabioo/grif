import { expect, test } from "vite-plus/test";
import { formatSize, isMac, parseRelease } from "../../src/scripts/release";

const folder = "https://github.com/CallMeFabioo/grif/releases/download/v1.2.3/";
const asset = (name: string, size: number, url = folder + name) => ({
  name,
  size,
  browser_download_url: url,
});

test("reads the version and both files", () => {
  const windows = asset("Grif-1.2.3-windows-x64-setup.exe", 3_448_215);
  const macos = asset("Grif-1.2.3-macos-arm64.dmg", 2_050_541);
  const release = parseRelease({
    tag_name: "v1.2.3",
    assets: [macos, windows, asset("latest.json", 444)],
  });
  expect(release).toEqual({
    version: "1.2.3",
    files: {
      windows: { url: windows.browser_download_url, size: windows.size },
      macos: { url: macos.browser_download_url, size: macos.size },
    },
  });
});

test("ignores a file from another address", () => {
  const name = "Grif-1.2.3-windows-x64-setup.exe";
  const assets = [asset(name, 1, `https://example.com/${name}`)];
  expect(parseRelease({ tag_name: "v1.2.3", assets })?.files).toEqual({});
});

test("rejects answers it doesn't know", () => {
  for (const body of [null, "", {}, { tag_name: "nightly", assets: [] }, { tag_name: "v1.2.3" }]) {
    expect(parseRelease(body)).toBeNull();
  }
});

test("writes sizes in the page's language", () => {
  expect(formatSize(3_448_215, "pt-BR")).toBe("3,4 MB");
  expect(formatSize(2_050_541, "en")).toBe("2.1 MB");
});

test("an iPad is not a Mac", () => {
  const agent = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)";
  expect(isMac(agent, 0)).toBe(true);
  expect(isMac(agent, 5)).toBe(false);
  expect(isMac("Mozilla/5.0 (Windows NT 10.0; Win64; x64)", 0)).toBe(false);
});
