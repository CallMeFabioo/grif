import type { FeatureId, GroupId } from "./groups";

export type Locale = "pt-BR" | "en";

/** The words inside the drawn desktop. */
export interface SceneText {
  shop: string;
  product: string;
  price: string;
  quantity: string;
  add: string;
  chat: string;
  complaint: readonly [string, string];
  request: string;
  message: string;
  clock: string;
}

/** What the scripts need. It goes to the page as JSON. */
export interface ClientText {
  scene: SceneText;
  hints: Record<"ready" | "selecting" | "recording" | "paused" | "saved", string>;
  again: string;
  close: string;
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
  hero: { title: string; text: string; download: string; demo: string };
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
