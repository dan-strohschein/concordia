// Edits to a profile or a position query, one undo step each (`ai.file_edit`, M23b 23b.3).
import { useCallback, useRef, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";

/** A change at a JSON Pointer; null takes out what is there. */
export interface FileChange {
  at: string;
  value: unknown;
}

/** A JSON Pointer step. */
export const step = (name: string | number): string => `/${String(name).replaceAll("~", "~0").replaceAll("/", "~1")}`;

export function useFileEdit(session: EditorSession, path: string) {
  const [refused, setRefused] = useState<string>();
  const queue = useRef<Promise<void>>(Promise.resolve());
  const edit = useCallback(
    (...changes: FileChange[]) => {
      const send = () =>
        session.call("ai.file_edit", { path, changes, actor: EDITOR_ACTOR }).then(
          () => setRefused(undefined),
          (e: unknown) => setRefused(e instanceof Error ? e.message : String(e)),
        );
      queue.current = queue.current.then(send);
    },
    [session, path],
  );
  return { edit, refused, dismiss: () => setRefused(undefined) };
}
