// Which workspace tabs show agent presence now: the scene on an agent's scene edit, a graph when its
// panel reports one, the board while an agent works a task. Dots fade PRESENCE_MS after the last edit.
import { useCallback, useEffect, useMemo, useState } from "react";

import type { EditorSession } from "../engine/session";
import { boardBusy, editsScene, isAgentEdit, markPresence, type Presence, PRESENCE_MS, present } from "./presence";

type Task = { status: string; assignee: string | null };

/** The tabs with an agent in them, and `mark` for panels that detect their own agent edits. */
export function usePresence(session: EditorSession, tasks: readonly Task[]) {
  const [seen, setSeen] = useState<Presence>({});
  const [now, setNow] = useState(() => Date.now());
  const mark = useCallback((id: string) => {
    const at = Date.now();
    setNow(at);
    setSeen((s) => markPresence(s, id, at));
  }, []);
  useEffect(
    () =>
      session.onEvent((e) => {
        if (isAgentEdit(e) && editsScene(e)) mark("scene");
      }),
    [session, mark],
  );
  // Re-render when the newest dot is due to fade.
  const latest = Math.max(0, ...Object.values(seen));
  useEffect(() => {
    if (latest === 0) return;
    const timer = setTimeout(() => setNow(Date.now()), Math.max(0, latest + PRESENCE_MS - Date.now()));
    return () => clearTimeout(timer);
  }, [latest]);
  const busy = boardBusy(tasks);
  const agents = useMemo(() => {
    const ids = new Set(Object.keys(seen).filter((id) => present(seen, id, now)));
    if (busy) ids.add("board");
    return ids;
  }, [seen, now, busy]);
  return { agents, mark };
}
