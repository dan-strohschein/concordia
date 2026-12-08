// The Sequence editor's playback clock (M20 20.4, ADR-0420): pure functions over a small state.
// Time × speed advances a fractional frame while playing; stepping lands on whole frames. The
// engine is asked for whatever frame the clock shows, so a slow render skips frames, never lags.

/** Where playback is and how it moves. */
export interface Playback {
  /** The frame shown (fractional while playing). */
  frame: number;
  playing: boolean;
  /** 1 plays forward, -1 in reverse. */
  direction: 1 | -1;
  /** Playback rate multiplier (0.1..=10). */
  speed: number;
  /** Wraps at either end instead of stopping. */
  loop: boolean;
}

/** A clip's timing: frames per second and its last frame. */
export interface Timing {
  rate: number;
  frames: number;
}

export const STOPPED: Playback = { frame: 0, playing: false, direction: 1, speed: 1, loop: true };

export const MIN_SPEED = 0.1;
export const MAX_SPEED = 10;

const valid = (t: Timing) => Number.isFinite(t.rate) && t.rate > 0 && Number.isFinite(t.frames) && t.frames > 0;

/** `frame` inside the clip: wrapped when looping, else held at the ends. */
export function place(frame: number, t: Timing, loop: boolean): number {
  if (!valid(t) || !Number.isFinite(frame)) return 0;
  if (!loop) return Math.min(Math.max(frame, 0), t.frames);
  const wrapped = frame % t.frames;
  return wrapped < 0 ? wrapped + t.frames : wrapped;
}

/** Advances a playing clock by `seconds` of wall time; reaching an end without loop stops there. */
export function tick(p: Playback, seconds: number, t: Timing): Playback {
  if (!p.playing || !valid(t) || !Number.isFinite(seconds) || seconds <= 0) return p;
  const next = p.frame + seconds * t.rate * p.speed * p.direction;
  if (p.loop) return { ...p, frame: place(next, t, true) };
  if (next >= t.frames) return { ...p, frame: t.frames, playing: false };
  if (next <= 0) return { ...p, frame: 0, playing: false };
  return { ...p, frame: next };
}

/** Plays in `direction`; playing from the far end of a non-looping clip starts over. */
export function play(p: Playback, direction: 1 | -1, t: Timing): Playback {
  let frame = p.frame;
  if (!p.loop && direction === 1 && frame >= t.frames) frame = 0;
  if (!p.loop && direction === -1 && frame <= 0) frame = t.frames;
  return { ...p, frame, playing: true, direction };
}

export const pause = (p: Playback): Playback => ({ ...p, playing: false });

/** Pauses on the whole frame `by` frames away (from a fractional frame, the next one that way). */
export function step(p: Playback, by: 1 | -1, t: Timing): Playback {
  if (!valid(t)) return pause(p);
  const from = by > 0 ? Math.floor(p.frame + 1e-6) : Math.ceil(p.frame - 1e-6);
  return { ...p, playing: false, frame: place(from + by, t, p.loop) };
}

export const toStart = (p: Playback): Playback => ({ ...p, playing: false, frame: 0 });
export const toEnd = (p: Playback, t: Timing): Playback => ({ ...p, playing: false, frame: valid(t) ? t.frames : 0 });

/** Shows `frame` (scrubbing), paused, held inside the clip. */
export const seek = (p: Playback, frame: number, t: Timing): Playback => ({
  ...p,
  playing: false,
  frame: place(frame, t, false),
});

export const setSpeed = (p: Playback, speed: number): Playback =>
  Number.isFinite(speed) ? { ...p, speed: Math.min(Math.max(speed, MIN_SPEED), MAX_SPEED) } : p;

export const toggleLoop = (p: Playback): Playback => ({ ...p, loop: !p.loop });
