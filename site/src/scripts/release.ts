export type System = "windows" | "macos";

export interface Release {
  version: string;
  files: Partial<Record<System, { url: string; size: number }>>;
}

const LATEST = "https://api.github.com/repos/CallMeFabioo/grif/releases/latest";
const DOWNLOADS = "https://github.com/CallMeFabioo/grif/releases/download/";
const ENDINGS = { windows: "-windows-x64-setup.exe", macos: "-macos-arm64.dmg" } as const;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null;

/** Reads the version and the files. Links that lead anywhere else are ignored. */
export function parseRelease(body: unknown): Release | null {
  if (!isRecord(body) || typeof body["tag_name"] !== "string") return null;
  const version = /^v(\d+\.\d+\.\d+)$/.exec(body["tag_name"])?.[1];
  if (!version || !Array.isArray(body["assets"])) return null;
  const files: Release["files"] = {};
  for (const asset of body["assets"] as unknown[]) {
    if (!isRecord(asset)) continue;
    const { name, size, browser_download_url: url } = asset;
    if (typeof name !== "string" || typeof url !== "string") continue;
    if (!Number.isSafeInteger(size) || !url.startsWith(DOWNLOADS)) continue;
    for (const system of ["windows", "macos"] as const) {
      if (name.endsWith(ENDINGS[system])) files[system] = { url, size: size as number };
    }
  }
  return { version, files };
}

export async function fetchRelease(): Promise<Release | null> {
  try {
    const response = await fetch(LATEST, {
      credentials: "omit",
      referrerPolicy: "no-referrer",
      signal: AbortSignal.timeout(8000),
    });
    return response.ok ? parseRelease(await response.json()) : null;
  } catch {
    return null;
  }
}

export const formatSize = (bytes: number, locale: string) =>
  new Intl.NumberFormat(locale, {
    style: "unit",
    unit: "megabyte",
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(bytes / 1e6);

/** An iPad asks for desktop pages with a Mac user agent, so touch rules it out. */
export const isMac = (userAgent: string, touchPoints: number) =>
  userAgent.includes("Macintosh") && touchPoints <= 1;
