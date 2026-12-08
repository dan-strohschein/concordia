// Fly mode (ADR-0383): while the right button is held, W/A/S/D move, Q/E go down and up and Shift
// goes faster. `FlyKeys` turns held keys into one frame's [right, up, forward] metres.

/** Shift's speed multiplier. */
export const FLY_BOOST = 4;
/** The longest frame flown in one step (s), so a stall never jumps the camera. */
export const MAX_FLY_STEP_S = 0.1;

/** Each flight key's [right, up, forward] direction. */
const DIRECTIONS: Record<string, [number, number, number]> = {
  w: [0, 0, 1],
  s: [0, 0, -1],
  a: [-1, 0, 0],
  d: [1, 0, 0],
  q: [0, -1, 0],
  e: [0, 1, 0],
};

/** The flight keys held down. */
export class FlyKeys {
  private readonly held = new Set<string>();

  /** Notes `key` held; returns whether it is a flight key. */
  down(key: string): boolean {
    const k = key.toLowerCase();
    if (!(k in DIRECTIONS)) return false;
    this.held.add(k);
    return true;
  }

  up(key: string): void {
    this.held.delete(key.toLowerCase());
  }

  clear(): void {
    this.held.clear();
  }

  /** [right, up, forward] metres for a frame of `dt` seconds at `speed` m/s, or undefined when
   * the held keys don't move. */
  step(dt: number, boost: boolean, speed: number): [number, number, number] | undefined {
    if (!(dt > 0) || !Number.isFinite(dt) || !(speed > 0)) return undefined;
    const sum: [number, number, number] = [0, 0, 0];
    for (const k of this.held) {
      const [r, u, f] = DIRECTIONS[k] ?? [0, 0, 0];
      sum[0] += r;
      sum[1] += u;
      sum[2] += f;
    }
    if (sum.every((v) => v === 0)) return undefined;
    const metres = Math.min(dt, MAX_FLY_STEP_S) * speed * (boost ? FLY_BOOST : 1);
    return [sum[0] * metres, sum[1] * metres, sum[2] * metres];
  }
}
