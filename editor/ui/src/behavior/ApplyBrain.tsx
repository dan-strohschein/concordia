// The Apply button (M23b 23b.2, ADR-0304 E2 and E8): hands the brain as it is now to the actors in
// play. While play is recorded it says why it can't, and offers to start again.
import { useState } from "react";

import { JsonRpcError } from "../api/client";
import type { EditorSession } from "../engine/session";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import type { InPlay } from "./brain";

interface Applied {
  restarted: boolean;
  saved: string | null;
  recording: string | null;
}

const HINTS: Record<InPlay, string> = {
  none: "No actor in play uses this brain. Press Play first.",
  current: "Actors in play already do this.",
  older: "Actors in play do what this brain said before. Apply hands them this one.",
};

interface Props {
  session: EditorSession;
  path: string;
  play: InPlay;
  /** Whether the brain has problems, so actors can't take it. */
  broken: boolean;
  /** Called as Apply is pressed. */
  onStart: () => void;
  /** Told what happened, for the status line. */
  onDone: (message: string) => void;
}

export function ApplyBrain({ session, path, play, broken, onStart, onDone }: Props) {
  const [why, setWhy] = useState<string>();
  const [busy, setBusy] = useState(false);
  const apply = async (restart: boolean) => {
    setBusy(true);
    onStart();
    try {
      const done = await session.call<Applied>("ai.apply", restart ? { path, restart } : { path });
      setWhy(undefined);
      onDone(
        done.restarted
          ? `Play started again. The recording so far is saved as ${done.saved}; the new one goes to ${done.recording}.`
          : "Applied: actors decide afresh with this brain.",
      );
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      const recorded = !restart && e instanceof JsonRpcError && e.kind === "PlayRecorded";
      setWhy(recorded ? message : undefined);
      if (!recorded) onDone(message);
    } finally {
      setBusy(false);
    }
  };
  const ready = play === "older" && !broken && !busy;
  return (
    <>
      <Button
        variant={play === "older" ? "primary" : "plain"}
        disabled={!ready}
        title={broken ? "Fix the problems first: actors keep the brain they have." : HINTS[play]}
        onClick={() => void apply(false)}
      >
        {play === "current" ? "Applied" : "Apply"}
      </Button>
      {why !== undefined && (
        <Dialog
          label="Play is being recorded"
          onCancel={() => setWhy(undefined)}
          actions={
            <>
              <Button autoFocus onClick={() => setWhy(undefined)}>
                Cancel
              </Button>
              <Button variant="primary" disabled={busy} onClick={() => void apply(true)}>
                Apply and restart
              </Button>
            </>
          }
        >
          <div className="cn-brain-asking">
            <strong>Play is being recorded</strong>
            <p>
              A recording keeps what the player does, not changes to files. With a new brain halfway through, it would
              no longer replay.
            </p>
            <p>
              <b>Apply and restart</b> saves the recording so far, starts play from the beginning with the new brain,
              and records that under a new name. The saved one replays only with the brain it was made with.
            </p>
            <p>
              <b>Cancel</b> leaves play and the recording as they are.
            </p>
          </div>
        </Dialog>
      )}
    </>
  );
}
