// The viewport's heads-up labels: the projection (and "Playing"), and which agents are editing the scene.
import { useEffect } from "react";

import type { EditorSession } from "../engine/session";
import { editsScene, isAgentEdit } from "../workspace/presence";
import { useFading } from "../workspace/useFading";

interface Props {
  session: EditorSession;
  world: "edit" | "play";
  ortho: boolean;
  /** The game has the keyboard. */
  gameKeys?: boolean;
}

/** Agents whose scene edits arrived in the last few seconds, by actor id. */
function useEditingAgents(session: EditorSession): ReadonlySet<string> {
  const { ids, mark } = useFading();
  useEffect(
    () =>
      session.onEvent((e) => {
        if (isAgentEdit(e) && editsScene(e)) mark(String(e.actor));
      }),
    [session, mark],
  );
  return ids;
}

/** The overlay labels on the viewport's corners. */
export function ViewportHud({ session, world, ortho, gameKeys = false }: Props) {
  const agents = useEditingAgents(session);
  return (
    <>
      <div role="status" aria-label="Viewport" className="cn-hud cn-hud-left">
        {world === "play" && (
          <span className="cn-hud-chip" data-state="playing">
            Playing
          </span>
        )}
        {gameKeys && (
          <span className="cn-hud-chip" data-state="playing">
            Keys go to the game · Esc to stop
          </span>
        )}
        <span className="cn-hud-chip">{ortho ? "Orthographic" : "Perspective"}</span>
      </div>
      <div className="cn-hud cn-hud-right">
        {[...agents].map((actor) => (
          <span key={actor} className="cn-hud-chip" data-agent="true">
            <span data-presence="" aria-hidden /> {actor} editing
          </span>
        ))}
      </div>
    </>
  );
}
