// The Nightfall design tokens (ADR-0380): the only place the editor's colours, type, sizes and
// motion are written. Components read them as CSS variables (`applyTheme`).

/** Every colour, by role. */
export const colour = {
  // Surfaces, darkest first.
  void: "#05070D",
  hull: "#0B1020",
  deck: "#111831",
  rim: "#1E2A4A",
  // Text.
  starlight: "#E6EEFF",
  haze: "#8FA0C4",
  mute: "#7385AB",
  /** Disabled text only. */
  faint: "#5B6A8E",
  // The two crews.
  /** What the human touches: selection, focus, primary actions. */
  ion: "#3EE6FF",
  /** What agents touch: presence, edits, ownership, suggestions. */
  synapse: "#A78BFA",
  // Signals.
  /** Live (the simulation running) and success. */
  pulse: "#3DF5A6",
  /** Attention: questions, escalations, warnings. */
  amber: "#FFB547",
  /** Faults: errors and refusals. */
  plasma: "#FF4D6D",
  /** The Z axis: a blue, so Y (pulse) and Z differ in lightness. */
  cobalt: "#4D8DFF",
} as const;

export type ColourName = keyof typeof colour;

/** Icon colours by kind of thing (files, entities): never the crew or signal colours. */
export const kind = {
  folder: "#E8C268",
  scene: "#7FDBCA",
  model: "#8AB4FF",
  material: "#FF8FD1",
  image: "#9BE37A",
  graph: "#6FA8FF",
  prefab: "#FFA45C",
  lut: "#FFD1A6",
  file: "#8FA0C4",
} as const;

export type KindName = keyof typeof kind;

/** Graph node families: a node's header and accents, by its library category. */
export const node = {
  event: "#5CF2B0",
  flow: "#FFD166",
  math: "#6FA8FF",
  vector: "#4FE3E8",
  component: "#FF9A5C",
  signal: "#FF6FB5",
  variable: "#B8E86A",
  behavior: "#FF7A90",
  layer: "#F2A6FF",
  operator: "#A9B8FF",
  output: "#FFF1A8",
  player: "#7EE8C4",
  blend: "#8FC8FF",
  machine: "#FFB86B",
  other: "#9AA8C8",
} as const;

export type NodeFamily = keyof typeof node;

/** Graph pin and wire colours by the value's type (`--t-*`): a pin shows what it carries. */
export const pinType = {
  exec: "#EEF2FF",
  bool: "#FF6B6B",
  int: "#2FD9A0",
  float: "#A6E05A",
  string: "#FF7AE0",
  vector: "#FFC94D",
  rotation: "#FF9F45",
  entity: "#4CC9FF",
  asset: "#D9B38C",
  struct: "#6F86FF",
  generic: "#AAB4CC",
  layer: "#E7A8FF",
  pose: "#9DF5D2",
} as const;

export type PinKind = keyof typeof pinType;

/** The gizmo's and the Inspector's axis colours. */
export const axis = { x: "plasma", y: "pulse", z: "cobalt" } as const satisfies Record<string, ColourName>;

/** Text on a ground that must meet WCAG AA: 4.5:1, or 3:1 when `large` (24 px, or 19 px bold, and up). */
export interface TextPair {
  text: ColourName;
  ground: ColourName;
  large?: boolean;
}

const GROUNDS = ["void", "hull", "deck"] as const satisfies readonly ColourName[];
const TEXTS = ["starlight", "haze", "mute", "ion", "synapse", "pulse", "amber", "plasma", "cobalt"] as const;

/** Every text and ground combination the editor uses. */
export const TEXT_PAIRS: readonly TextPair[] = [
  ...TEXTS.flatMap((text) => GROUNDS.map((ground) => ({ text, ground }))),
  // Dark text on filled accent buttons and badges.
  ...(["ion", "synapse", "pulse", "amber", "plasma"] as const).map((ground) => ({ text: "void" as const, ground })),
  // Disabled text is exempt from AA; it still keeps large-text contrast.
  ...GROUNDS.map((ground) => ({ text: "faint" as const, ground, large: true })),
];

/** Colours that must be told apart by lightness as well as hue (colour-blind safety). */
export const DISTINCT_PAIRS: readonly (readonly [ColourName, ColourName])[] = [
  ["ion", "synapse"],
  ["pulse", "plasma"],
  [axis.y, axis.x],
  [axis.y, axis.z],
];

/** Font stacks: the bundled faces first (`fonts.ts`), then system fallbacks. */
export const font = {
  display: "'Chakra Petch', 'Inter', system-ui, sans-serif",
  ui: "'Inter', system-ui, sans-serif",
  mono: "'JetBrains Mono', ui-monospace, monospace",
} as const;

/** The type scale in px; 13 is the base. */
export const size = { xs: 12, base: 13, md: 15, lg: 20, xl: 28 } as const;

/** Corner radii in px. */
export const radius = { sm: 3, md: 6, lg: 8 } as const;

/** Spacing steps in px. */
export const space = { 1: 4, 2: 8, 3: 12, 4: 16, 5: 24 } as const;

/** Motion durations in ms; every animation stops under reduced motion. */
export const motion = { fast: 120, base: 180, sweep: 550, pulse: 2200 } as const;
