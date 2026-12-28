import type { FeatureId } from "./groups";
import type { Locale } from "./types";

/** The second of each recording to show to visitors who prefer less motion. */
const STILLS: Record<FeatureId, number> = {
  area: 5.2,
  window: 1.7,
  pause: 4.5,
  replay: 6,
  mask: 4.6,
  halo: 3.8,
  clicks: 1.45,
  keys: 4.5,
  zoom: 1.8,
  trim: 6.5,
  speed: 5,
  idle: 5.5,
  freeze: 7.5,
  copy: 3.2,
  limit: 8.5,
  recent: 3.6,
};

const FILES = import.meta.glob<string>("../assets/clips/*.{mp4,webp}", {
  eager: true,
  import: "default",
  query: "?url",
});

/** The recording of the real app that shows a feature. */
export function clipFor(feature: FeatureId, locale: Locale) {
  const name = `../assets/clips/${feature}-${locale === "en" ? "en" : "pt"}`;
  const video = FILES[`${name}.mp4`];
  const poster = FILES[`${name}.webp`];
  if (!video || !poster) throw new Error(`Missing clip ${name}`);
  return { video, poster, still: STILLS[feature] };
}
