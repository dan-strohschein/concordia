// One setting in a form (M23b 23b.3): a box or a list for its kind of value. What can't be read
// stays, with the reason, and isn't sent.
import { useId, useState } from "react";

import { useDraft } from "../ui/useDraft";
import type { Kind } from "./values";

interface Props {
  label: string;
  kind: Kind;
  value: unknown;
  /** Words after the box: `m/s`. */
  unit?: string | undefined;
  /** Texts to offer. */
  offers?: readonly string[] | undefined;
  onCommit: (value: unknown) => void;
}

export function ValueField({ label, kind, value, unit, offers, onCommit }: Props) {
  const shown = value === undefined || value === null ? "" : kind.show(value);
  const draft = useDraft(shown);
  const [wrong, setWrong] = useState<string>();
  const list = useId();
  const said = draft.typed ? wrong : undefined;
  const revert = () => {
    draft.drop();
    setWrong(undefined);
  };
  const send = () => {
    if (draft.text === shown) return revert();
    const read = kind.read(draft.text);
    if ("wrong" in read) return setWrong(read.wrong);
    setWrong(undefined);
    draft.sent();
    onCommit(read.value);
  };
  if (kind.choices !== undefined)
    return (
      <select
        className="cn-field"
        aria-label={label}
        value={shown}
        onChange={(e) => onCommit(kind.choices?.[e.target.value])}
      >
        {shown === "" && <option value="">not set</option>}
        {Object.keys(kind.choices).map((name) => (
          <option key={name}>{name}</option>
        ))}
      </select>
    );
  return (
    <span className="cn-form-value">
      <input
        className="cn-field"
        aria-label={label}
        value={draft.text}
        placeholder="not set"
        aria-invalid={said !== undefined}
        list={offers === undefined ? undefined : list}
        onChange={(e) => draft.type(e.target.value)}
        onBlur={send}
        onKeyDown={(e) => {
          if (e.key === "Enter") send();
          if (e.key === "Escape") revert();
        }}
      />
      {unit !== undefined && <i>{unit}</i>}
      {offers !== undefined && (
        <datalist id={list}>
          {offers.map((o) => (
            <option key={o} value={o} />
          ))}
        </datalist>
      )}
      {said !== undefined && (
        <small role="alert" className="cn-graph-error">
          {said}
        </small>
      )}
    </span>
  );
}
