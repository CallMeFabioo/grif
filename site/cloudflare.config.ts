import { defineConfig } from "cf/config";

export default defineConfig({
  worker: {
    name: "grif-site",
    compatibilityDate: "2026-12-17",
    workersDev: false,
    previewUrls: false,
    domains: ["grif.fabiodecarvalho.dev"],
    assets: { notFoundHandling: "404-page" },
  },
});
