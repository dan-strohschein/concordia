// What the engine reads from a behavior file, read again whenever a file changes, whoever changed
// it (M23b, ADR-0304).
import { useEffect, useRef, useState } from "react";

import { Coalescer } from "../engine/coalesce";
import type { EditorSession } from "../engine/session";
import { isAgentEdit } from "../workspace/presence";

const TOPICS = new Set(["edit", "asset", "scene", "sim"]);

/** `method`'s answer for the file at `path`; `onAgentEdit` hears of an agent's change to it. */
export function useReading<T>(session: EditorSession, method: string, path: string, onAgentEdit?: () => void) {
  const [reading, setReading] = useState<T>();
  const [error, setError] = useState<string>();
  const [again, setAgain] = useState<() => void>();
  const agentEdit = useRef(onAgentEdit);
  useEffect(() => {
    agentEdit.current = onAgentEdit;
  });
  useEffect(() => {
    let stopped = false;
    let last: string | undefined;
    let byAgent = false;
    const reader = new Coalescer(async () => {
      const agent = byAgent;
      byAgent = false;
      try {
        const next = await session.call<T>(method, { path });
        if (stopped) return;
        setError(undefined);
        // Most edits are to other files: the same answer changes nothing on screen.
        const text = JSON.stringify(next);
        if (text === last) return;
        if (agent && last !== undefined) agentEdit.current?.();
        last = text;
        setReading(next);
      } catch (e) {
        if (!stopped) setError(e instanceof Error ? e.message : String(e));
      }
    });
    reader.request();
    setAgain(() => () => reader.request());
    const off = session.onEvent((e) => {
      if (isAgentEdit(e)) byAgent = true;
      if (TOPICS.has(e.topic)) reader.request();
    });
    return () => {
      stopped = true;
      off();
    };
  }, [session, method, path]);
  return { reading, error, again };
}
