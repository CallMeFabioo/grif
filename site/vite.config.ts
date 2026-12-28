import { defineConfig } from "vite-plus";

export default defineConfig({
  fmt: {
    printWidth: 100,
    ignorePatterns: ["pnpm-lock.yaml", "dist/**", ".astro/**", ".cloudflare/**"],
  },
  lint: {
    ignorePatterns: ["dist/**", ".astro/**", ".cloudflare/**"],
    options: { typeAware: true, typeCheck: true },
  },
  test: { include: ["tests/unit/**/*.test.ts"] },
});
