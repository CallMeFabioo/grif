import { defineConfig } from "astro/config";

// Scripts and styles stay in files because the security policy in
// public/_headers blocks inline ones.
export default defineConfig({
  site: "https://grif.fabiodecarvalho.dev",
  build: { inlineStylesheets: "never" },
  vite: { build: { assetsInlineLimit: 0 } },
});
