# Grif site

The landing page for `grif.fabiodecarvalho.dev`, in Portuguese at `/` and in English at `/en/`. It is a static Astro site on its own assets-only Cloudflare Worker, with the same setup as the Runeshot site.

## Work on it

Use Node 24.22+ and pnpm. The browser tests use the installed Google Chrome.

```powershell
pnpm --dir site install --frozen-lockfile
pnpm --dir site dev
```

Before a commit, run

```powershell
pnpm --dir site check         # format, lint and types, with Vite+
pnpm --dir site test          # unit tests
pnpm --dir site test:browser  # builds, then opens the page at desktop and phone sizes
```

| Folder            | Contents                                                                                                 |
| ----------------- | -------------------------------------------------------------------------------------------------------- |
| `src/i18n`        | Main site copy. Change `pt.ts` and `en.ts` together. The types require the same keys in both.            |
| `src/demo`        | The interactive tram scene, recording controls and GIF export.                                           |
| `src/scripts`     | The downloads and the loop that repaints the page                                                        |
| `src/components`  | Markup, with the styles in `src/styles`                                                                  |
| `public/_headers` | Security policy and caching. It blocks inline scripts and styles, and every connection but GitHub's API. |

The demo uses the same Blood module to paint the tram backdrop and the landscapes along the page. The tram uses the recording clock for deterministic playback and export. Decorative scenes only paint near the viewport and stay still with reduced motion. If WebAssembly cannot load, the tram runs over a static coastal background.

The localized demo records up to ten seconds of the animated scene, without screen capture or uploads. The preview, editor, practice chat and GIF encoder use the same selected frames. The editor starts with a four-second example. The scene offers zoom, cursor highlighting, a mask and replay of up to four seconds (separate from the desktop app’s replay settings). No message leaves the page. The encoder loads on demand and limits the output to 500 × 320 pixels. The controls on the native app itself are in English.

Each feature shows a recording of the real app. The files are in `src/assets/clips`, one in each language, and `src/i18n/clips.ts` lists them. They show the drawn desktop, never a real one. **Pointer halo**, **Click rings**, **Shortcuts** and **Zoom** are GIFs that Grif saved. The others were filmed on Windows with a build of Grif that has one change: its overlays don't ask to stay out of captures (`OVERLAY_PRIVATE` in `native/grif_win.c`). Never release that build. Record a clip again when the part of the app that it shows changes.

To add a feature, put its recordings in `src/assets/clips`, its still in `src/i18n/clips.ts`, its text in both languages and its place in `src/i18n/groups.ts`.

After changing the first screen, run `pnpm --dir site share-images` to update the pictures shown when someone shares a link.

## Animated home page

`/` and `/en/` run a pixel landscape and a three-second recorder locally. Click the sky for fireworks, change the lighting during a recording or move the frame before recording. The arrow keys move it, Shift speeds them up and Home restores the original area.

Blood draws the scene, crops the selection and encodes thirty frames at 10 fps. The web and desktop encoders share `pkg/giflzw`. Astro supplies the text in `src/components/Home.astro`. The browser host in `src/lab` handles events, the canvas, playback and downloads. A dedicated worker runs the encoder. The Explore Grif link opens the tram demo at `/demo/` or `/en/demo/`. Its logo returns to the home page in the same language.

Cloudflare builds the site from the checked-in `lab/lab.wasm`. When changing Blood sources, rebuild the module from the repository root with Blood 0.0.23 and LLVM 21.1.8 on Windows, including `wasm-ld`. Windows CI checks that the module matches a clean build.

```powershell
$db = Join-Path $env:TEMP ("grif-lab-" + [guid]::NewGuid())
blood --db $db build lab --target wasm32-unknown-unknown --emit cdylib --release -o site/lab/lab.wasm
```

## Releases

A new version of Grif does not require a new version of the site. The page asks GitHub's API for the latest release and points the buttons to its installer and disk image, with the version and the sizes. If GitHub doesn't answer, the buttons open the page of the latest release. The page finds the files by the end of their names, `-windows-x64-setup.exe` and `-macos-arm64.dmg`, so change `src/scripts/release.ts` if those change.

Requirements such as "Windows 11" are text in `src/i18n`. Update them when a release changes them.

## Deploy

Every push to `main` that changes `site/` checks, builds and publishes the site through Cloudflare's Workers Builds. The name and the domain come from `cloudflare.config.ts`. `pnpm --dir site run deploy` builds the site and publishes it from your computer. To check a deploy without credentials or changes:

```powershell
pnpm --dir site build
pnpm --dir site exec cf deploy ./dist --dry-run
```
