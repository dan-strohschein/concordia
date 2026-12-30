// The actor an entity picked in the game belongs to (M23b 23b.4): a click lands on a body part, and
// the brain is on the actor above it.
import { useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";

/** An actor and its brain's file. */
export interface Thinker {
  id: string;
  name: string;
  tree: string;
}
interface Read {
  components: { Name?: string; Parent?: string; "ai.Brain"?: { tree: string } };
}
/** Deeper than any body is built. */
const MOST_UP = 32;

async function thinkerOf(session: EditorSession, picked: string): Promise<Thinker | undefined> {
  let id = picked;
  for (let up = 0; up < MOST_UP; up++) {
    const { components } = await session.call<Read>("entity.get", { id, world: "play" });
    const tree = components["ai.Brain"]?.tree;
    if (tree) return { id, name: components.Name ?? "it", tree };
    if (components.Parent === undefined) return undefined;
    id = components.Parent;
  }
  return undefined;
}

/** The actor `picked` is part of, if it has a brain; nothing is asked without a pick. */
export function useActorOf(session: EditorSession, picked: string | undefined): Thinker | undefined {
  const [found, setFound] = useState<{ of: string; actor: Thinker | undefined }>();
  useEffect(() => {
    if (picked === undefined) return;
    let stopped = false;
    const note = (actor: Thinker | undefined) => !stopped && setFound({ of: picked, actor });
    thinkerOf(session, picked).then(note, () => note(undefined));
    return () => {
      stopped = true;
    };
  }, [session, picked]);
  return found?.of === picked ? found?.actor : undefined;
}
