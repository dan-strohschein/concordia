// Viewport navigation settings (ADR-0383): per user, in local storage like the sound settings.
// Zoom follows how far a scroll moved; drags scale by their sensitivity.
import type { KeyValueStore } from "../files/recent";

export interface NavSettings {
  /** Zoom steps per 100 pixels (or one wheel notch) of scrolling, 0.1–5. */
  zoomSensitivity: number;
  /** Orbit speed, 0.1–5. */
  orbitSensitivity: number;
  /** Pan speed, 0.1–5. */
  panSensitivity: number;
  /** Scrolling away zooms out instead of in. */
  invertZoom: boolean;
}

export const DEFAULT_NAV: NavSettings = {
  zoomSensitivity: 1,
  orbitSensitivity: 1,
  panSensitivity: 1,
  invertZoom: false,
};

/** The lowest and highest sensitivity. */
export const SENSITIVITY = { min: 0.1, max: 5 } as const;

const KEY = "concordia.navigation";
/** Pixels of scrolling per zoom step at sensitivity 1 (the shell's `PIXELS_PER_ZOOM_STEP`). */
const PIXELS_PER_STEP = 100;
/** A wheel notch as browsers report it in lines. */
const LINES_PER_STEP = 3;

const inRange = (v: unknown): v is number =>
  typeof v === "number" && Number.isFinite(v) && v >= SENSITIVITY.min && v <= SENSITIVITY.max;

/** Why `s` can't be used, or undefined when it can. */
function problem(s: NavSettings): string | undefined {
  for (const [name, v] of [
    ["zoom", s.zoomSensitivity],
    ["orbit", s.orbitSensitivity],
    ["pan", s.panSensitivity],
  ] as const) {
    if (!inRange(v)) return `${name} sensitivity must be within ${SENSITIVITY.min}–${SENSITIVITY.max}, got ${v}`;
  }
  return undefined;
}

/** The stored settings; anything missing, malformed or out of range is the default. */
export function loadNav(store: KeyValueStore | undefined): NavSettings {
  let raw: unknown;
  try {
    raw = JSON.parse(store?.getItem(KEY) ?? "null");
  } catch {
    return DEFAULT_NAV;
  }
  if (typeof raw !== "object" || raw === null) return DEFAULT_NAV;
  const r = raw as Record<string, unknown>;
  const pick = (k: "zoomSensitivity" | "orbitSensitivity" | "panSensitivity") =>
    inRange(r[k]) ? r[k] : DEFAULT_NAV[k];
  return {
    zoomSensitivity: pick("zoomSensitivity"),
    orbitSensitivity: pick("orbitSensitivity"),
    panSensitivity: pick("panSensitivity"),
    invertZoom: typeof r["invertZoom"] === "boolean" ? r["invertZoom"] : DEFAULT_NAV.invertZoom,
  };
}

/** Stores `settings`; a sensitivity out of range is refused. */
export function saveNav(store: KeyValueStore | undefined, settings: NavSettings): void {
  const why = problem(settings);
  if (why !== undefined) throw new RangeError(why);
  store?.setItem(KEY, JSON.stringify(settings));
}

/** Zoom steps for a wheel event (positive zooms out), or undefined when it didn't move. */
export function wheelZoom(e: { deltaY: number; deltaMode: number }, s: NavSettings): number | undefined {
  if (e.deltaY === 0 || !Number.isFinite(e.deltaY)) return undefined;
  const steps =
    e.deltaMode === 0 ? e.deltaY / PIXELS_PER_STEP : e.deltaMode === 1 ? e.deltaY / LINES_PER_STEP : e.deltaY;
  return steps * s.zoomSensitivity * (s.invertZoom ? -1 : 1);
}

/** A drag of [dx, dy] pixels scaled by `sensitivity`. */
export const scaledDrag = (d: [number, number], sensitivity: number): [number, number] => [
  d[0] * sensitivity,
  d[1] * sensitivity,
];
