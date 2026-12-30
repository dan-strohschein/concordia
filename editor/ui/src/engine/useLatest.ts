// Asks the engine again whenever the question changes: one request in flight, the latest question
// winning. For answers that follow a gesture, such as a curve being dragged.
import { useEffect, useRef, useState } from "react";

import type { EditorSession } from "./session";

export interface Answer<R> {
  /** The question answered, as JSON. */
  to: string;
  result?: R;
  error?: string;
}

/** The last answer to `method`; no `params`, no question. */
export function useLatest<R>(session: EditorSession, method: string, params: object | undefined) {
  const [answer, setAnswer] = useState<Answer<R>>();
  const busy = useRef(false);
  const next = useRef<string>(undefined);
  const asked = params === undefined ? undefined : JSON.stringify(params);
  useEffect(() => {
    next.current = asked;
    const pump = () => {
      const to = next.current;
      if (busy.current || to === undefined) return;
      next.current = undefined;
      busy.current = true;
      session
        .call<R>(method, JSON.parse(to) as Record<string, unknown>)
        .then(
          (result) => setAnswer({ to, result }),
          (e: unknown) => setAnswer({ to, error: e instanceof Error ? e.message : String(e) }),
        )
        .finally(() => {
          busy.current = false;
          pump();
        });
    };
    pump();
  }, [session, method, asked]);
  return { answer, current: answer !== undefined && answer.to === asked };
}
