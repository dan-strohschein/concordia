// The timeline's pure model (M20 20.6): frame ↔ pixel, zoom, the ruler's ticks, notify lanes,
// snapping, where a dragged notify lands and the edits that move it, and which notifies the playhead
// just crossed (they flash).
import type { ClipEdit } from "../../api/generated/MethodAnimClipApplyParams";
import type { EventRow } from "../../api/generated/MethodAnimClipGetResult";

export type { ClipEdit, EventRow };

/** How frames map to pixels: `pxPerFrame` wide, frame `offset` at x = 0. */
export interface TimeScale {
  pxPerFrame: number;
  offset: number;
}

/** Zoom limits, in pixels per frame. */
export const MIN_PX_PER_FRAME = 0.25;
export const MAX_PX_PER_FRAME = 200;
/** Space kept either side of the clip when fitting it. */
const FIT_MARGIN = 12;

const clampZoom = (px: number) => Math.min(Math.max(px, MIN_PX_PER_FRAME), MAX_PX_PER_FRAME);

/** A scale showing all `frames` in `width` pixels. */
export function fitScale(frames: number, width: number): TimeScale {
  if (!(frames > 0) || !(width > 0)) return { pxPerFrame: 1, offset: 0 };
  const usable = Math.max(width - 2 * FIT_MARGIN, 1);
  const pxPerFrame = clampZoom(usable / frames);
  return { pxPerFrame, offset: -FIT_MARGIN / pxPerFrame };
}

export const frameToPx = (s: TimeScale, frame: number): number => (frame - s.offset) * s.pxPerFrame;
export const pxToFrame = (s: TimeScale, px: number): number => px / s.pxPerFrame + s.offset;

/** Zooms by `factor`, keeping the frame under `px` where it is. */
export function zoomAround(s: TimeScale, factor: number, px: number): TimeScale {
  if (!(factor > 0) || !Number.isFinite(factor)) return s;
  const anchor = pxToFrame(s, px);
  const pxPerFrame = clampZoom(s.pxPerFrame * factor);
  return { pxPerFrame, offset: anchor - px / pxPerFrame };
}

/** Pans by `dx` pixels. */
export const panBy = (s: TimeScale, dx: number): TimeScale => ({ ...s, offset: s.offset - dx / s.pxPerFrame });

/** A frame held inside the clip (0..=frames), on a whole frame when `whole`. */
export function snapFrame(frame: number, frames: number, whole = true): number {
  const f = whole ? Math.round(frame) : frame;
  return Math.min(Math.max(Number.isFinite(f) ? f : 0, 0), Math.max(frames, 0));
}

/** Steps a labelled tick may take: each at least this many pixels apart. */
const TICK_STEPS = [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000];
const MIN_TICK_PX = 48;

/** The ruler's labelled ticks visible in `width` pixels, inside the clip. */
export function rulerTicks(s: TimeScale, width: number, frames: number): number[] {
  const step = TICK_STEPS.find((t) => t * s.pxPerFrame >= MIN_TICK_PX) ?? TICK_STEPS[TICK_STEPS.length - 1] ?? 1;
  const first = Math.max(0, Math.ceil(pxToFrame(s, 0) / step) * step);
  const last = Math.min(frames, pxToFrame(s, width));
  const out: number[] = [];
  for (let f = first; f <= last && out.length < 1000; f += step) out.push(f);
  return out;
}

/** One notify track and the firings on it. */
export interface Lane {
  track: string;
  notifies: EventRow[];
}

/** The firings sorted onto their tracks (an unknown track lands on the first). */
export function lanes(tracks: readonly string[], events: readonly EventRow[]): Lane[] {
  const names = tracks.length > 0 ? tracks : ["1"];
  const by = new Map(names.map((t) => [t, [] as EventRow[]]));
  for (const e of events) (by.get(e.track) ?? by.get(names[0] as string))?.push(e);
  return names.map((track) => ({ track, notifies: by.get(track) ?? [] }));
}

/** Where a notify dragged by (`dx`, `dLanes`) lands. */
export function dragTarget(
  row: EventRow,
  dx: number,
  dLanes: number,
  scale: TimeScale,
  tracks: readonly string[],
  frames: number,
  whole = true,
): { frame: number; track: string } {
  const frame = snapFrame(row.frame + dx / scale.pxPerFrame, frames, whole);
  const from = Math.max(tracks.indexOf(row.track), 0);
  const to = Math.min(Math.max(from + Math.round(dLanes), 0), Math.max(tracks.length - 1, 0));
  return { frame, track: tracks[to] ?? row.track };
}

/** The edit that moves `row` to (`frame`, `track`), or none when it stays put. */
export function moveEdits(row: EventRow, to: { frame: number; track: string }): ClipEdit[] {
  const frame = to.frame !== row.frame ? { frame: to.frame } : {};
  const track = to.track !== row.track ? { track: to.track } : {};
  if (Object.keys(frame).length === 0 && Object.keys(track).length === 0) return [];
  return [{ MoveEvent: { name: row.name, index: row.index, ...frame, ...track } }];
}

/** How long (in seconds) a notify flashes after the playhead crosses it. */
export const FLASH_SECONDS = 0.25;

/** Whether the playhead, playing forward at `frame`, crossed `at` in the last `window` frames
 * (wrapping round a looping clip of `frames`). */
export function justFired(at: number, frame: number, window: number, frames: number, looping: boolean): boolean {
  const behind = frame - at;
  if (behind >= 0) return behind < window;
  return looping && frames > 0 && behind + frames < window;
}

/** A notify's begin time in seconds. */
export const beginTime = (frame: number, rate: number): number => (rate > 0 ? frame / rate : 0);

/** A frame from a begin time in seconds (whole on text clips). */
export const frameAt = (seconds: number, rate: number, frames: number, whole: boolean): number =>
  snapFrame(seconds * rate, frames, whole);

/** A new track's name: the lowest number not taken (Unreal names them 1, 2, 3…). */
export function nextTrackName(tracks: readonly string[]): string {
  for (let n = 1; ; n++) if (!tracks.includes(String(n))) return String(n);
}
