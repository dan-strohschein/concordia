// The timeline's transport (M20 20.4): To Front, Step Back, Play Reverse, Record, Play Forward,
// Step Forward, To End and Loop, as in Unreal's animation editors (Loop shows red when on). Record
// isn't built yet. Space plays and pauses; the arrow keys step.
import { Icon, type IconName } from "../icons/Icon";
import "../ui/styles";
import { pause, play, type Playback, step, type Timing, toEnd, toggleLoop, toStart } from "./playback";

interface Props {
  playback: Playback;
  timing: Timing;
  onChange: (next: Playback) => void;
}

interface Control {
  label: string;
  icon: IconName;
  run?: () => Playback;
  flip?: boolean;
  pressed?: boolean;
  hint?: string;
}

export function Transport({ playback: p, timing: t, onChange }: Props) {
  const forward = p.playing && p.direction === 1;
  const reverse = p.playing && p.direction === -1;
  const controls: Control[] = [
    { label: "To Front", icon: "toFront", run: () => toStart(p) },
    { label: "Step Back", icon: "stepBack", run: () => step(p, -1, t) },
    reverse
      ? { label: "Pause", icon: "pause", run: () => pause(p) }
      : { label: "Play Reverse", icon: "play", flip: true, run: () => play(p, -1, t) },
    { label: "Record", icon: "record", hint: "Not yet" },
    forward
      ? { label: "Pause", icon: "pause", run: () => pause(p) }
      : { label: "Play Forward", icon: "play", run: () => play(p, 1, t) },
    { label: "Step Forward", icon: "caretRight", run: () => step(p, 1, t) },
    { label: "To End", icon: "toEnd", run: () => toEnd(p, t) },
    { label: "Loop", icon: "loop", pressed: p.loop, run: () => toggleLoop(p) },
  ];
  return (
    <div role="toolbar" aria-label="Transport" className="cn-anim-transport">
      {controls.map((c, i) => (
        <button
          key={`${c.label}-${i}`}
          type="button"
          className="cn-iconbtn"
          aria-label={c.label}
          title={c.hint === undefined ? c.label : `${c.label}: ${c.hint}`}
          aria-pressed={c.pressed}
          data-loop={c.icon === "loop" && c.pressed ? "on" : undefined}
          disabled={c.run === undefined}
          onClick={() => c.run !== undefined && onChange(c.run())}
        >
          <span className={c.flip === true ? "cn-flip" : undefined}>
            <Icon name={c.icon} size={14} />
          </span>
        </button>
      ))}
    </div>
  );
}

/** The transport's keys: Space plays forward or pauses, ← and → step a frame. */
export function transportKey(key: string, p: Playback, t: Timing): Playback | undefined {
  if (key === " ") return p.playing ? pause(p) : play(p, 1, t);
  if (key === "ArrowLeft") return step(p, -1, t);
  if (key === "ArrowRight") return step(p, 1, t);
  return undefined;
}
