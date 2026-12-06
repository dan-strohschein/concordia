// Which workspace tabs show agent presence now: the scene on an agent's scene edit, a graph when its
// panel reports one, the board while an agent works a task. Dots fade PRESENCE_MS after the last edit.
import { useEffect, useMemo } from "react";

import type { EditorSession } from "../engine/session";
import { boardBusy, editsScene, isAgentEdit } from "./presence";
import { useFading } from "./useFading";

type Task = { status: string; assignee: string | null };

/** The tabs with an agent in them, and `mark` for panels that detect their own agent edits. */
export function usePresence(session: EditorSession, tasks: readonly Task[]) {
  const { ids, mark } = useFading();
  useEffect(
    () =>
      session.onEvent((e) => {
        if (isAgentEdit(e) && editsScene(e)) mark("scene");
      }),
    [session, mark],
  );
  const busy = boardBusy(tasks);
  const agents = useMemo(() => (busy ? new Set([...ids, "board"]) : ids), [ids, busy]);
  return { agents, mark };
}
