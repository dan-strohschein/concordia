// The run toolbar: play, pause, step and stop, with a clear playing state (pulse green and a live
// strip along the title bar).
import { MAX_CLIENTS } from "../network/playtest";
import { IconButton } from "../ui/IconButton";
import "./shell.css";

export type RunMethod = "sim.play" | "sim.pause" | "sim.step" | "sim.stop";

interface Props {
  playing: boolean;
  onRun: (method: RunMethod) => void;
  /** How many client windows Play opens, and choosing it; networked projects only. */
  clients?: { count: number; onChoose: (count: number) => void } | undefined;
}

const COUNTS = Array.from({ length: MAX_CLIENTS + 1 }, (_, n) => n);
const choice = (n: number) => (n === 0 ? "In the editor" : n === 1 ? "1 client window" : `${n} client windows`);

/** The run controls; titles are what scripts and tests find them by. */
export function RunToolbar({ playing, onRun, clients }: Props) {
  return (
    <>
      <div role="toolbar" aria-label="Run" className="cn-run" data-state={playing ? "playing" : "editing"}>
        <IconButton icon="play" label="Play" pressed={playing} onClick={() => onRun("sim.play")} />
        {clients !== undefined && (
          <select
            className="cn-field"
            aria-label="Play with"
            title="Play with client windows joining this editor as their server"
            value={clients.count}
            disabled={playing}
            onChange={(e) => clients.onChoose(Number(e.target.value))}
          >
            {COUNTS.map((n) => (
              <option key={n} value={n}>
                {choice(n)}
              </option>
            ))}
          </select>
        )}
        <IconButton icon="pause" label="Pause" onClick={() => onRun("sim.pause")} />
        <IconButton icon="step" label="Step 1 tick" onClick={() => onRun("sim.step")} />
        <IconButton icon="stop" label="Stop" onClick={() => onRun("sim.stop")} />
      </div>
      {playing && <div role="status" aria-label="Simulation running" className="cn-live" />}
    </>
  );
}
