// The editor's sound cues (ADR-0380), as data: each is one or more synthesized tones, as tuned in
// the theme lab. Nothing is sampled, so there are no audio files to license.

/** One tone: frequency (Hz, gliding to `f2`), length (s), peak gain at full volume, start offset (s). */
export interface Tone {
  f: number;
  f2?: number;
  dur: number;
  g: number;
  type?: OscillatorType;
  at?: number;
}

export type CueName = "hover" | "click" | "confirm" | "refused" | "agent" | "escalate" | "play" | "stop" | "commit";

const chime = [880, 1320, 1760].map((f, i): Tone => ({ f, dur: 0.4, g: 0.045, type: "triangle", at: i * 0.08 }));

export const CUES: Readonly<Record<CueName, readonly Tone[]>> = {
  hover: [{ f: 2400, dur: 0.03, g: 0.025 }],
  click: [{ f: 1300, f2: 800, dur: 0.05, g: 0.08, type: "triangle" }],
  confirm: [
    { f: 660, dur: 0.09, g: 0.07 },
    { f: 990, dur: 0.16, g: 0.07, at: 0.07 },
  ],
  refused: [
    { f: 190, f2: 140, dur: 0.16, g: 0.05, type: "square" },
    { f: 190, f2: 130, dur: 0.18, g: 0.05, type: "square", at: 0.13 },
  ],
  agent: chime,
  escalate: [
    { f: 1046, dur: 0.13, g: 0.08, type: "triangle" },
    { f: 1046, dur: 0.2, g: 0.08, type: "triangle", at: 0.17 },
  ],
  play: [{ f: 280, f2: 980, dur: 0.28, g: 0.07 }],
  stop: [{ f: 900, f2: 240, dur: 0.28, g: 0.07 }],
  commit: [
    { f: 523, dur: 0.12, g: 0.05, type: "triangle" },
    { f: 784, dur: 0.22, g: 0.05, type: "triangle", at: 0.05 },
  ],
};

/** Interface ticks: off unless the viewer turns them on. */
export const TICKS: ReadonlySet<CueName> = new Set<CueName>(["hover", "click"]);
