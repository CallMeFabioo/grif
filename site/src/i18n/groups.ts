/** The order of the features on the page. Each one has a recording in src/assets/clips. */
export const GROUPS = [
  { id: "record", features: ["area", "window", "pause", "replay", "mask"] },
  { id: "show", features: ["halo", "clicks", "keys", "zoom"] },
  { id: "edit", features: ["trim", "speed", "idle", "freeze"] },
  { id: "send", features: ["copy", "limit", "recent"] },
] as const;

export type GroupId = (typeof GROUPS)[number]["id"];
export type FeatureId = (typeof GROUPS)[number]["features"][number];
