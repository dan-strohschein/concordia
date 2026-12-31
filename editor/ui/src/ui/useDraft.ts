// What is being typed in a box, until it is sent or dropped.
import { useState } from "react";

export interface Draft {
  /** What the box shows: the typed text, else the value it has. */
  text: string;
  /** Whether that is typed text. */
  typed: boolean;
  type: (text: string) => void;
  /** Drops the typed text. */
  drop: () => void;
  /** Drops it because it was sent: the next new value is the answer to that. */
  sent: () => void;
}

/** Typed text belongs to the value it was started from: a new value drops it, but the answer to
 * one's own last change does not. */
export function useDraft(shown: string): Draft {
  const [draft, setDraft] = useState<{ base: string; text: string }>();
  const [sentFrom, setSentFrom] = useState<string>();
  if (sentFrom !== undefined && sentFrom !== shown) {
    setSentFrom(undefined);
    if (draft !== undefined && draft.base === sentFrom) setDraft({ ...draft, base: shown });
  }
  const typed = draft !== undefined && draft.base === shown;
  return {
    text: typed ? draft.text : shown,
    typed,
    type: (text) => setDraft({ base: shown, text }),
    drop: () => setDraft(undefined),
    sent: () => {
      setDraft(undefined);
      setSentFrom(shown);
    },
  };
}
