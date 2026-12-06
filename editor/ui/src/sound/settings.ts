// Sound settings, per viewer, kept in localStorage (like the launcher's terminal choice).
import type { KeyValueStore } from "../files/recent";

export interface SoundSettings {
  /** Master switch. */
  enabled: boolean;
  /** Master volume, 0–1. */
  volume: number;
  /** Hover and click ticks from the building blocks. */
  ticks: boolean;
}

export const DEFAULT_SOUND: SoundSettings = { enabled: true, volume: 0.6, ticks: false };

const KEY = "concordia.sound";

const clamp = (v: number) => Math.min(1, Math.max(0, v));

/** The stored settings; anything missing or malformed falls back to the default. */
export function loadSound(store: KeyValueStore | undefined): SoundSettings {
  let raw: unknown;
  try {
    raw = JSON.parse(store?.getItem(KEY) ?? "null");
  } catch {
    return DEFAULT_SOUND;
  }
  if (typeof raw !== "object" || raw === null) return DEFAULT_SOUND;
  const r = raw as Record<string, unknown>;
  return {
    enabled: typeof r["enabled"] === "boolean" ? r["enabled"] : DEFAULT_SOUND.enabled,
    volume: typeof r["volume"] === "number" && Number.isFinite(r["volume"]) ? clamp(r["volume"]) : DEFAULT_SOUND.volume,
    ticks: typeof r["ticks"] === "boolean" ? r["ticks"] : DEFAULT_SOUND.ticks,
  };
}

/** Stores `settings`; a volume outside 0–1 is refused. */
export function saveSound(store: KeyValueStore | undefined, settings: SoundSettings): void {
  if (!(settings.volume >= 0 && settings.volume <= 1)) throw new RangeError("volume must be within 0–1");
  store?.setItem(KEY, JSON.stringify(settings));
}
