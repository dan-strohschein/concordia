// The key model shared by the dope sheet and the curve editor (M20 20.7; layers reuse it in 20.8):
// key ids, box selection, the edits that move, delete, reshape and set keys, and the curve
// editor's value axis and tangent handles. Curves themselves are sampled by the engine
// (`anim.curve_sample`), never here.
import type { ClipEdit, Interp, Key as WireKey } from "../../api/generated/MethodAnimClipApplyParams";
import { frameToPx, type TimeScale } from "./model";

/** A key's tangent: automatic, flat, or explicit slopes in and out (value units per frame). */
export type Tangent = "Auto" | "Flat" | { User: [number, number] };
export type { Interp };

/** One key of a channel. */
export interface Key {
  frame: number;
  value: number;
  interp?: Interp;
  tangent?: Tangent;
}

/** Which keys an edit addresses. */
export type KeyGroup = "curves" | "layers";

/** A key's id: `<channel>@<frame>`. */
export type KeyId = string;

export const keyId = (channel: string, frame: number): KeyId => `${channel}@${frame}`;

/** The channel and frame of `id` (channels may contain `@`; the frame follows the last one). */
export function parseKeyId(id: KeyId): { channel: string; frame: number } {
  const at = id.lastIndexOf("@");
  return { channel: id.slice(0, at), frame: Number(id.slice(at + 1)) };
}

/** One channel's row in the dope sheet. */
export interface KeyRow {
  channel: string;
  keys: Key[];
}

/** The channels as rows, sorted by name. */
export const keyRows = (channels: Readonly<Record<string, Key[]>>): KeyRow[] =>
  Object.keys(channels)
    .sort()
    .map((channel) => ({ channel, keys: channels[channel] ?? [] }));

/** The keys inside a box (x in px from the lanes' left, y in px from the first row's top). */
export function keysInBox(
  rows: readonly KeyRow[],
  scale: TimeScale,
  rowHeight: number,
  box: { x0: number; x1: number; y0: number; y1: number },
): Set<KeyId> {
  const [left, right] = [Math.min(box.x0, box.x1), Math.max(box.x0, box.x1)];
  const [top, bottom] = [Math.min(box.y0, box.y1), Math.max(box.y0, box.y1)];
  const first = Math.max(Math.floor(top / rowHeight), 0);
  const last = Math.min(Math.floor(bottom / rowHeight), rows.length - 1);
  const out = new Set<KeyId>();
  for (let r = first; r <= last; r++) {
    const row = rows[r];
    if (row === undefined) continue;
    for (const k of row.keys) {
      const x = frameToPx(scale, k.frame);
      if (x >= left && x <= right) out.add(keyId(row.channel, k.frame));
    }
  }
  return out;
}

/** The selection's frames by channel, each sorted. */
export function byChannel(selection: Iterable<KeyId>): Map<string, number[]> {
  const out = new Map<string, number[]>();
  for (const id of selection) {
    const { channel, frame } = parseKeyId(id);
    out.set(channel, [...(out.get(channel) ?? []), frame]);
  }
  out.forEach((frames) => frames.sort((a, b) => a - b));
  return out;
}

/** How far the selection may move: `by` held so every key stays in 0..=frames. */
export function clampMove(selection: Iterable<KeyId>, by: number, frames: number): number {
  let [lo, hi] = [Infinity, -Infinity];
  for (const id of selection) {
    const { frame } = parseKeyId(id);
    lo = Math.min(lo, frame);
    hi = Math.max(hi, frame);
  }
  if (lo === Infinity) return 0;
  return Math.min(Math.max(Math.round(by), -lo), frames - hi);
}

/** The edits that move the selection `by` frames (none for 0). */
export function moveKeyEdits(on: KeyGroup, selection: Iterable<KeyId>, by: number): ClipEdit[] {
  if (by === 0) return [];
  return [...byChannel(selection)].map(([channel, frames]) => ({ MoveKeys: { on, channel, frames, by } }));
}

/** The selection moved `by` frames. */
export const movedSelection = (selection: Iterable<KeyId>, by: number): Set<KeyId> =>
  new Set([...selection].map((id) => parseKeyId(id)).map((k) => keyId(k.channel, k.frame + by)));

/** The edits that delete the selection. */
export const deleteKeyEdits = (on: KeyGroup, selection: Iterable<KeyId>): ClipEdit[] =>
  [...byChannel(selection)].map(([channel, frames]) => ({ DeleteKeys: { on, channel, frames } }));

/** The edits that give the selection an interpolation and/or a tangent. */
export function shapeEdits(
  on: KeyGroup,
  selection: Iterable<KeyId>,
  shape: { interp?: Interp; tangent?: Tangent },
): ClipEdit[] {
  return [...byChannel(selection)].map(([channel, frames]) => ({
    SetKeyShape: { on, channel, frames, ...shape } as Extract<ClipEdit, { SetKeyShape: unknown }>["SetKeyShape"],
  }));
}

/** The edit that sets whole keys on a channel (a key on a keyed frame replaces it). */
export const setKeyEdits = (on: KeyGroup, channel: string, keys: Key[]): ClipEdit[] => [
  { SetKeys: { on, channel, keys: keys as WireKey[] } },
];

/** The value axis of the curve editor: `min` at the bottom, `max` at the top of `height` px. */
export interface ValueAxis {
  min: number;
  max: number;
  height: number;
}

/** An axis fitting `values` with 10% headroom (a flat curve gets ±1). */
export function fitValues(values: readonly number[], height: number): ValueAxis {
  const finite = values.filter(Number.isFinite);
  let min = Math.min(...finite);
  let max = Math.max(...finite);
  if (finite.length === 0) [min, max] = [-1, 1];
  if (max - min < 1e-6) [min, max] = [min - 1, max + 1];
  const pad = (max - min) * 0.1;
  return { min: min - pad, max: max + pad, height };
}

export const valueToY = (a: ValueAxis, v: number): number => ((a.max - v) / (a.max - a.min)) * a.height;
export const yToValue = (a: ValueAxis, y: number): number => a.max - (y / a.height) * (a.max - a.min);

/** A tangent handle's length in px. */
export const HANDLE_PX = 36;

/** Where a key's in and out handles sit for `slope` (value units per frame), in px from the key. */
export function handleOffsets(slope: number, scale: TimeScale, axis: ValueAxis): { dx: number; dy: number } {
  const pxPerValue = axis.height / (axis.max - axis.min);
  const dx = scale.pxPerFrame;
  const dy = -slope * pxPerValue;
  const len = Math.hypot(dx, dy) || 1;
  return { dx: (dx / len) * HANDLE_PX, dy: (dy / len) * HANDLE_PX };
}

/** The slope a handle dragged to (dx, dy) px from its key stands for (value units per frame). */
export function slopeOf(dx: number, dy: number, scale: TimeScale, axis: ValueAxis): number {
  const pxPerValue = axis.height / (axis.max - axis.min);
  const frames = Math.abs(dx) / scale.pxPerFrame;
  if (frames < 1e-6) return dy <= 0 ? 1e6 : -1e6;
  return (-dy / pxPerValue / frames) * Math.sign(dx);
}

/** The frames to sample a curve at to draw it: every `stepPx` across the clip's visible part. */
export function sampleFrames(scale: TimeScale, width: number, frames: number, stepPx = 2): number[] {
  const out: number[] = [];
  const first = Math.max(0, scale.offset);
  const last = Math.min(frames, scale.offset + width / scale.pxPerFrame);
  const step = stepPx / scale.pxPerFrame;
  for (let f = first; f < last && out.length < 8192; f += step) out.push(f);
  if (last >= first) out.push(last);
  return out;
}
