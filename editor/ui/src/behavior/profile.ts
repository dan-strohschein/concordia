// A behavior profile as a form (M23b 23b.3): the settings, in plain words, and where each one's
// value comes from. The values and defaults are the engine's (`ai.profile_read`).
import { step } from "./useFileEdit";
import { type Kind, limit, notice, number, order, pick, sides, span, truth, whole } from "./values";

type Json = Record<string, unknown>;
/** One layer's settings, as the file has them. */
export type Layer = Json;

export interface ProfileReading {
  profile: { brain: string; settings: Layer; variants: Record<string, Layer> };
  defaults: Record<string, Json>;
  brains: Record<string, { keys: Record<string, string>; actions: string[] }>;
  problems: { at: string; problem: string }[];
}

export interface Setting {
  name: string;
  label: string;
  kind: Kind;
  unit?: string;
}
const s = (name: string, label: string, kind: Kind, unit?: string): Setting => ({
  name,
  label,
  kind,
  ...(unit === undefined ? {} : { unit }),
});

/** Settings with one value each, by group. */
export const GROUPS: { at: string; title: string; settings: Setting[] }[] = [
  {
    at: "moves",
    title: "Moving",
    settings: [
      s("walk", "Walking speed", number, "m/s"),
      s("run", "Running speed", number, "m/s"),
      s("turn", "Turning speed", number, "°/s"),
      s("face_travel", "Faces where it walks", truth),
      s("can_dodge", "Notices danger under it", truth),
      s("reaction", "Notices after", span, "s"),
    ],
  },
  {
    at: "senses",
    title: "Senses",
    settings: [
      s("sight_range", "Sees", number, "m"),
      s("sight_fov", "View cone", number, "°"),
      s("hearing_range", "Hears", number, "m"),
      s("memory_seconds", "Remembers for", number, "s"),
      s("eye_height", "Eye height", number, "m"),
      s("notices", "Hostile sides", sides),
    ],
  },
  {
    at: "give_up",
    title: "Giving up a chase",
    settings: [
      s("after_seconds", "Gives up after", limit, "s"),
      s("beyond_home", "Gives up beyond", limit, "m from home"),
      s("rest_seconds", "Then leaves them alone for", number, "s"),
    ],
  },
  {
    at: "calls",
    title: "Calling others",
    settings: [
      s("range", "Its calls carry", number, "m"),
      s("delay", "Answers after", span, "s"),
      s("pass_on", "Passes calls on", truth),
      s("join", "Joins the caller's group", truth),
    ],
  },
];

/** Settings a profile has any number of, by name. */
export const NAMED: { at: string; title: string; one: string; defaults: string; settings: Setting[] }[] = [
  {
    at: "interests",
    title: "What it looks out for",
    one: "interest",
    defaults: "interest",
    settings: [s("enabled", "On", truth), s("notices", "Notices", notice), s("pick", "Chooses", pick)],
  },
  {
    at: "actions",
    title: "What it can do",
    one: "action",
    defaults: "action",
    settings: [
      s("enabled", "On", truth),
      s("min_range", "From", number, "m"),
      s("max_range", "Up to", number, "m"),
      s("weight", "How often", number),
      s("cooldown", "Rests", number, "s"),
    ],
  },
  {
    at: "pools",
    title: "Turns others take with it",
    one: "turn pool",
    defaults: "pool",
    settings: [
      s("limit", "At once", whole),
      s("order", "Goes first", order),
      s("hold_seconds", "Taken back after", number, "s"),
    ],
  },
];

/** Where a value comes from: this layer, the profile below a variant, or the engine. */
export type From = "here" | "profile" | "default";

const inside = (value: unknown, path: readonly string[]): unknown =>
  path.reduce<unknown>((at, name) => (at as Json | undefined)?.[name], value);

/** The value at `path` for `variant` (none: the profile itself), and where it comes from. */
export function valueOf(
  reading: ProfileReading,
  variant: string | undefined,
  path: readonly string[],
  fallback?: unknown,
): { value: unknown; from: From } {
  const { settings, variants } = reading.profile;
  const own = inside(variant === undefined ? settings : variants[variant], path);
  if (own !== undefined) return { value: own, from: "here" };
  const base = variant === undefined ? undefined : inside(settings, path);
  return base === undefined ? { value: fallback, from: "default" } : { value: base, from: "profile" };
}

/** Every name in the group `at`, the variant's own and the profile's. */
export function namesIn(reading: ProfileReading, variant: string | undefined, at: readonly string[]): string[] {
  const { settings, variants } = reading.profile;
  const layers = [settings, ...(variant === undefined ? [] : [variants[variant]])];
  return [...new Set(layers.flatMap((layer) => Object.keys((inside(layer, at) as Json | undefined) ?? {})))].sort();
}

/** The pointer to a layer's setting; the brain is the profile's own field outside a variant. */
export const pointer = (variant: string | undefined, path: readonly string[]): string => {
  if (variant === undefined && path[0] === "brain") return "/brain";
  const layer = variant === undefined ? "/settings" : `/variants${step(variant)}`;
  return layer + path.map(step).join("");
};
