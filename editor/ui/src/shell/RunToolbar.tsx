// The run toolbar: play, pause, step and stop, with a clear playing state (pulse green and a live
// strip along the title bar).
import { IconButton } from "../ui/IconButton";
import "./shell.css";

export type RunMethod = "sim.play" | "sim.pause" | "sim.step" | "sim.stop";

interface Props {
  playing: boolean;
  onRun: (method: RunMethod) => void;
}

/** The run controls; titles are what scripts and tests find them by. */
export function RunToolbar({ playing, onRun }: Props) {
  return (
    <>
      <div role="toolbar" aria-label="Run" className="cn-run" data-state={playing ? "playing" : "editing"}>
        <IconButton icon="play" label="Play" pressed={playing} onClick={() => onRun("sim.play")} />
        <IconButton icon="pause" label="Pause" onClick={() => onRun("sim.pause")} />
        <IconButton icon="step" label="Step 1 tick" onClick={() => onRun("sim.step")} />
        <IconButton icon="stop" label="Stop" onClick={() => onRun("sim.stop")} />
      </div>
      {playing && <div role="status" aria-label="Simulation running" className="cn-live" />}
    </>
  );
}
