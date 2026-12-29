import type { FeatureId, GroupId } from "./groups";

export type Locale = "pt-BR" | "en";

/** What the scripts need. It goes to the page as JSON. */
export interface ClientText {
  playSample: string;
  pauseSample: string;
  record: string;
  pause: string;
  resume: string;
  stop: string;
  reset: string;
  save: string;
  busy: string;
  error: string;
  animate: string;
  freeze: string;
  speed: string;
  hints: Record<"ready" | "selecting" | "recording" | "paused" | "saved", string>;
  again: string;

  /** Has `{name}` where the feature goes. */
  figure: string;
}

export interface SystemCopy {
  text: string;
  download: string;
}

export interface Copy {
  locale: Locale;
  path: string;
  other: { locale: Locale; path: string; label: string };
  title: string;
  description: string;
  shareImage: string;
  shareAlt: string;
  skip: string;
  menuLabel: string;
  menu: { features: string; shortcuts: string; privacy: string };
  download: string;
  extras: { title: string; items: readonly { name: string; text: string }[] };
  sample: { title: string; text: string; free: string; filename: string; caption: string };
  hero: { title: string; end: string; other: string; text: string; download: string; demo: string };
  groups: Record<GroupId, { title: string; lead: string }>;
  features: Record<FeatureId, { name: string; text: string }>;
  shortcuts: {
    title: string;
    lead: string;
    /** Keys in one list are pressed together. `drag` adds the mouse. */
    rows: readonly { keys: readonly string[]; drag?: string; action: string }[];
    mac: string;
  };
  privacy: { title: string; text: string; source: string };
  systems: { title: string; windows: SystemCopy; macos: SystemCopy };
  madeBy: string;
  notFound: { title: string; text: string; back: string };
  client: ClientText;
}
