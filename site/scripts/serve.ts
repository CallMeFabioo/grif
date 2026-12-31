// Serves dist/ with the rules in _headers, so the tests run under the same
// security policy as the published site.
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, join, normalize } from "node:path";

const root = join(import.meta.dirname, "../dist");
const port = Number(process.env["PORT"] ?? 4322);
const types: Record<string, string> = {
  ".css": "text/css",
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".wasm": "application/wasm",
  ".mp4": "video/mp4",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".txt": "text/plain",
  ".webp": "image/webp",
  ".woff2": "font/woff2",
  ".xml": "application/xml",
};

const rules: { pattern: string; headers: [string, string | null][] }[] = [];
for (const line of (await readFile(join(root, "_headers"), "utf8")).split("\n")) {
  const separator = line.indexOf(":");
  if (line.startsWith("/")) rules.push({ pattern: line.trim(), headers: [] });
  else if (line.trim().startsWith("! ")) rules.at(-1)?.headers.push([line.trim().slice(2), null]);
  // This one would force HTTPS on every other port of the computer that runs this.
  else if (separator > 0 && !line.includes("Strict-Transport-Security")) {
    const header: [string, string] = [
      line.slice(0, separator).trim(),
      line.slice(separator + 1).trim(),
    ];
    rules.at(-1)?.headers.push(header);
  }
}

// The site uses exact, permanent redirects for retired page addresses.
const redirects = new Map<string, string>();
for (const line of (await readFile(join(root, "_redirects"), "utf8")).split(/\r?\n/)) {
  const [from, to, status] = line.split(/\s+/);
  if (from && to && status === "301") redirects.set(from, to);
}

createServer(async (request, response) => {
  const { pathname } = new URL(request.url ?? "/", "http://localhost");
  for (const { pattern, headers } of rules) {
    if (pattern.endsWith("*") ? pathname.startsWith(pattern.slice(0, -1)) : pathname === pattern)
      for (const [name, value] of headers) {
        if (value === null) response.removeHeader(name);
        else response.setHeader(name, value);
      }
  }
  const destination = redirects.get(pathname);
  if (destination) {
    response.writeHead(301, { Location: destination }).end();
    return;
  }
  const path = normalize(pathname.endsWith("/") ? `${pathname}index.html` : pathname);
  const read = async (file: string, status: number) => {
    const body = await readFile(join(root, file));
    if (!response.hasHeader("Content-Type") || status === 404) {
      response.setHeader("Content-Type", types[extname(file)] ?? "text/plain");
    }
    response.writeHead(status).end(body);
  };
  await read(path, 200).catch(() => read("404.html", 404));
}).listen(port, "localhost", () => console.log(`http://localhost:${port}`));
