// A text box with a draft value: Enter or blur commits through `parse`, Escape reverts.
import { useState } from "react";

import "./styles";

interface Props {
  label: string;
  shown: string;
  /** The value to commit, or `undefined` when the text isn't valid (nothing is committed). */
  parse: (text: string) => unknown;
  onCommit: (value: unknown) => void;
  style?: React.CSSProperties | undefined;
  placeholder?: string | undefined;
}

/** One gesture is one commit: typing alone commits nothing. */
export function DraftField({ label, shown, parse, onCommit, style, placeholder }: Props) {
  // The draft belongs to the value it was started from; a new value from the engine resets it.
  const [edit, setEdit] = useState<{ base: string; text: string }>();
  const draft = edit !== undefined && edit.base === shown ? edit.text : shown;
  const setDraft = (text: string) => setEdit({ base: shown, text });
  const revert = () => setEdit(undefined);
  const commit = () => {
    const parsed = parse(draft);
    revert();
    if (parsed !== undefined && draft !== shown) onCommit(parsed);
  };
  return (
    <input
      className="cn-field"
      aria-label={label}
      value={draft}
      placeholder={placeholder}
      style={{ width: "100%", ...style }}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
        if (e.key === "Escape") revert();
      }}
    />
  );
}
