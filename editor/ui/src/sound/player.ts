// Plays cues through one AudioContext, made on the first user gesture (browsers refuse sound
// before one, and a cue at startup would startle).
import { CUES, type CueName, TICKS, type Tone } from "./cues";
import type { SoundSettings } from "./settings";

/** The part of `AudioContext` the player uses (a fake in tests). */
export interface AudioLike {
  state: string;
  currentTime: number;
  destination: unknown;
  resume(): Promise<void>;
  createOscillator(): {
    type: string;
    frequency: { setValueAtTime(v: number, t: number): void; exponentialRampToValueAtTime(v: number, t: number): void };
    connect(node: never): void;
    start(t: number): void;
    stop(t: number): void;
  };
  createGain(): {
    gain: {
      setValueAtTime(v: number, t: number): void;
      linearRampToValueAtTime(v: number, t: number): void;
      exponentialRampToValueAtTime(v: number, t: number): void;
    };
    connect(node: never): void;
  };
}

const SILENT = 0.0001;

export class SoundPlayer {
  private audio: AudioLike | undefined;
  private unlocked = false;

  constructor(
    private readonly make: () => AudioLike | undefined,
    private settings: SoundSettings,
  ) {}

  /** Applies new settings from the next cue on. */
  configure(settings: SoundSettings): void {
    this.settings = settings;
  }

  /** Call from a user gesture: makes (or resumes) the audio context. */
  unlock(): void {
    if (!this.unlocked) {
      this.unlocked = true;
      this.audio = this.make();
    }
    if (this.audio?.state === "suspended") void this.audio.resume();
  }

  /** Plays `cue` if sound is on, unlocked and the cue is allowed; returns whether it played. */
  play(cue: CueName): boolean {
    const s = this.settings;
    if (!this.audio || !s.enabled || s.volume <= 0 || (TICKS.has(cue) && !s.ticks)) return false;
    for (const tone of CUES[cue]) this.tone(this.audio, tone, s.volume);
    return true;
  }

  private tone(audio: AudioLike, o: Tone, volume: number): void {
    const t = audio.currentTime + (o.at ?? 0);
    const osc = audio.createOscillator();
    const gain = audio.createGain();
    osc.type = o.type ?? "sine";
    osc.frequency.setValueAtTime(o.f, t);
    if (o.f2 !== undefined) osc.frequency.exponentialRampToValueAtTime(o.f2, t + o.dur);
    gain.gain.setValueAtTime(SILENT, t);
    gain.gain.linearRampToValueAtTime(o.g * volume, t + 0.006);
    gain.gain.exponentialRampToValueAtTime(SILENT, t + o.dur);
    osc.connect(gain as never);
    gain.connect(audio.destination as never);
    osc.start(t);
    osc.stop(t + o.dur + 0.02);
  }
}
