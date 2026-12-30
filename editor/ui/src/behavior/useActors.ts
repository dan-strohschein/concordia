// The actors in play that have a brain, by name; asked again every second, since actors come and
// go during play without an event (M23b).
import { useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";

export interface Actor {
  id: string;
  /** Its name, numbered when others share it. */
  name: string;
  /** Its brain's file. */
  tree: string;
}
interface Row {
  id: string;
  components: { Name?: string; "ai.Brain"?: { tree: string } };
}
const REFRESH_MS = 1000;
const ASK = { with: ["ai.Brain"], select: ["Name", "ai.Brain"], world: "play", limit: 200 };

function named(rows: readonly Row[]): Actor[] {
  const total = new Map<string, number>();
  const nameOf = (r: Row) => r.components.Name ?? r.id;
  for (const r of rows) total.set(nameOf(r), (total.get(nameOf(r)) ?? 0) + 1);
  const seen = new Map<string, number>();
  return rows.map((r) => {
    const name = nameOf(r);
    const n = (seen.get(name) ?? 0) + 1;
    seen.set(name, n);
    const tree = r.components["ai.Brain"]?.tree ?? "";
    return { id: r.id, name: total.get(name) === 1 ? name : `${name} ${n}`, tree };
  });
}

/** The actors in play now; none are asked for while not `active`. */
export function useActors(session: EditorSession, active = true): Actor[] {
  const [actors, setActors] = useState<Actor[]>([]);
  useEffect(() => {
    if (!active) return;
    let stopped = false;
    const show = (rows: readonly Row[]) => {
      const next = named(rows);
      if (!stopped) setActors((now) => (JSON.stringify(now) === JSON.stringify(next) ? now : next));
    };
    const list = () =>
      void session.call<{ rows: Row[] }>("query.run", ASK).then(
        (r) => show(r.rows),
        () => show([]),
      );
    list();
    const timer = setInterval(list, REFRESH_MS);
    const off = session.onEvent((e) => {
      if (e.topic === "sim") list();
    });
    return () => {
      stopped = true;
      clearInterval(timer);
      off();
    };
  }, [session, active]);
  return actors;
}
