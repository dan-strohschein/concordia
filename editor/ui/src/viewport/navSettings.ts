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
  /** What a two-finger trackpad swipe does (a wheel always zooms). */
  trackpadSwipe: Swipe;
  /** Fly mode's speed, metres per second (0.5–50). */
  flySpeed: number;
}

/** A trackpad swipe's move. */
export type Swipe = "pan" | "zoom" | "orbit";
export const SWIPES: readonly Swipe[] = ["pan", "zoom", "orbit"];

export const DEFAULT_NAV: NavSettings = {
  zoomSensitivity: 1,
  orbitSensitivity: 1,
  panSensitivity: 1,
  invertZoom: false,
  trackpadSwipe: "pan",
  flySpeed: 5,
};

/** The slowest and fastest fly speed (m/s). */
export const FLY_SPEED = { min: 0.5, max: 50 } as const;

/** The lowest and highest sensitivity. */
export const SENSITIVITY = { min: 0.1, max: 5 } as const;

const KEY = "concordia.navigation";
/** Pixels of scrolling per zoom step at sensitivity 1 (the shell's `PIXELS_PER_ZOOM_STEP`). */
const PIXELS_PER_STEP = 100;
/** A wheel notch as browsers report it in lines. */
const LINES_PER_STEP = 3;

const flySpeedOk = (v: unknown): v is number =>
  typeof v === "number" && Number.isFinite(v) && v >= FLY_SPEED.min && v <= FLY_SPEED.max;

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
  if (!flySpeedOk(s.flySpeed))
    return `fly speed must be within ${FLY_SPEED.min}–${FLY_SPEED.max} m/s, got ${s.flySpeed}`;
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
    trackpadSwipe: SWIPES.find((s) => s === r["trackpadSwipe"]) ?? DEFAULT_NAV.trackpadSwipe,
    flySpeed: flySpeedOk(r["flySpeed"]) ? r["flySpeed"] : DEFAULT_NAV.flySpeed,
  };
}

/** The fields the desktop shell's native input uses (it refuses any others). */
export function shellNav(s: NavSettings) {
  const { zoomSensitivity, orbitSensitivity, panSensitivity, invertZoom, trackpadSwipe } = s;
  return { zoomSensitivity, orbitSensitivity, panSensitivity, invertZoom, trackpadSwipe };
}

/** Stores `settings`; a sensitivity or fly speed out of range is refused. */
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

/** Zoom steps for a pinch that scaled the view by `ratio`: spreading the fingers by 10% is one step
 * in (a step is 10%), so the scene follows them. Invert zoom doesn't apply to a pinch. */
export function pinchZoom(ratio: number, s: NavSettings): number | undefined {
  if (!(ratio > 0) || ratio === 1 || !Number.isFinite(ratio)) return undefined;
  return (-Math.log(ratio) / Math.log(1.1)) * s.zoomSensitivity;
}

/** The wheel event fields `wheelMove` reads. */
export interface WheelLike {
  deltaX: number;
  deltaY: number;
  deltaMode: number;
  ctrlKey: boolean;
}

/** Whether a wheel event looks like a trackpad: pixel deltas that are fractional or sideways.
 * (Browsers don't say; the macOS shell knows, and handles its own scrolling.) */
const fromTrackpad = (e: WheelLike) => e.deltaMode === 0 && (e.deltaX !== 0 || !Number.isInteger(e.deltaY));

/** The camera move for a wheel event: a pinch (Ctrl + wheel) or wheel zooms, a trackpad swipe does
 * what the settings say. Undefined when it didn't move. */
export function wheelMove(
  e: WheelLike,
  s: NavSettings,
): { zoom?: number; pan?: [number, number]; orbit?: [number, number] } | undefined {
  if (e.ctrlKey) {
    const zoom = pinchZoom(Math.exp(-e.deltaY / 100), s);
    return zoom === undefined ? undefined : { zoom };
  }
  if (fromTrackpad(e) && s.trackpadSwipe !== "zoom") {
    if (!(Number.isFinite(e.deltaX) && Number.isFinite(e.deltaY))) return undefined;
    // A wheel delta is the scroll's, opposite to the content: the scene follows the fingers.
    const fingers: [number, number] = [-e.deltaX, -e.deltaY];
    return s.trackpadSwipe === "pan"
      ? { pan: scaledDrag(fingers, s.panSensitivity) }
      : { orbit: scaledDrag(fingers, s.orbitSensitivity) };
  }
  const zoom = wheelZoom(e, s);
  return zoom === undefined ? undefined : { zoom };
}

/** A drag of [dx, dy] pixels scaled by `sensitivity`. */
export const scaledDrag = (d: [number, number], sensitivity: number): [number, number] => [
  d[0] * sensitivity,
  d[1] * sensitivity,
];
