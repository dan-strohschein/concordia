// A one-field dialog (Add Notify…, Notify Frame, Notify Begin Time…): Enter applies when the text
// parses, Escape cancels.
import { useState } from "react";

import { Dialog } from "../../ui/Dialog";

export interface PromptSpec<T> {
  title: string;
  label: string;
  initial: string;
  /** The value, or why the text is refused. */
  parse: (text: string) => { value: T } | { error: string };
  apply: (value: T) => void;
}

export function Prompt<T>({ spec, onClose }: { spec: PromptSpec<T>; onClose: () => void }) {
  const [text, setText] = useState(spec.initial);
  const parsed = spec.parse(text);
  const submit = () => {
    if ("error" in parsed) return;
    onClose();
    spec.apply(parsed.value);
  };
  return (
    <Dialog
      label={spec.title}
      onCancel={onClose}
      onSubmit={submit}
      actions={
        <>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" disabled={"error" in parsed}>
            OK
          </button>
        </>
      }
    >
      <label className="cn-prompt">
        <span>{spec.label}</span>
        <input autoFocus aria-label={spec.label} value={text} onChange={(e) => setText(e.target.value)} />
      </label>
      {"error" in parsed && <p className="cn-prompt-error">{parsed.error}</p>}
    </Dialog>
  );
}

/** A non-empty name. */
export const parseName = (text: string) =>
  text.trim() === "" ? { error: "A name can't be empty." } : { value: text.trim() };

/** A number in `min..=max`. */
export const parseNumber =
  (min: number, max: number, whole: boolean) =>
  (text: string): { value: number } | { error: string } => {
    const n = Number(text);
    if (text.trim() === "" || !Number.isFinite(n)) return { error: "Enter a number." };
    if (whole && !Number.isInteger(n)) return { error: "Enter a whole frame." };
    if (n < min || n > max) return { error: `Enter ${min}–${Number(max.toFixed(3))}.` };
    return { value: n };
  };
