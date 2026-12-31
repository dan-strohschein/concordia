// One setting of a step (M23b 23b.2): typed text is checked before it is sent, and stays, with the
// reason, while it is wrong.
import { useId, useState } from "react";

import type { GraphEdit, Input, PinDef } from "../graph/model";
import { useDraft } from "../ui/useDraft";
import { readValue } from "./edit";
import { literalText, opName } from "./words";

/** Settings that take one of a few words. */
const CHOICES: Record<string, Record<string, string>> = {
  op: { eq: "is", ne: "is not", lt: "<", le: "≤", gt: ">", ge: "≥", set: "is set", unset: "is not set" },
  abort: { none: "nothing", self: "this step", lower: "later steps" },
  policy: { all: "all work", one: "one works" },
};
/** Settings that name something the brain remembers. */
const KEYS = new Set(["key", "target_key", "about_key", "route_key", "around_key", "around"]);

interface Props {
  node: string;
  pin: PinDef;
  input: Input | undefined;
  /** What the brain remembers. */
  keys: string[];
  onEdit: (edits: GraphEdit[]) => void;
}

export function PinField({ node, pin, input, keys, onEdit }: Props) {
  const shown = input !== undefined && "Value" in input ? rawText(input) : "";
  const draft = useDraft(shown);
  const [wrong, setWrong] = useState<string>();
  const list = useId();
  const label = opName(`.${pin.name}`);
  const said = draft.typed ? wrong : undefined;

  const send = (next: string) => {
    setWrong(undefined);
    if (next === shown) return draft.drop();
    const change = (edit: GraphEdit) => {
      draft.sent();
      onEdit([edit]);
    };
    if (next.trim() === "" && !pin.required) return change({ Disconnect: { to: node, to_pin: pin.name } });
    const read = readValue(pin.ty, next);
    if ("value" in read) return change({ SetValue: { node, pin: pin.name, value: read.value } });
    draft.type(next);
    setWrong(read.wrong);
  };

  const choices =
    pin.ty === "bool" ? { true: "yes", false: "no" } : pin.ty === "String" ? CHOICES[pin.name] : undefined;
  if (choices !== undefined)
    return (
      <label className="cn-brain-field">
        <span>{label}</span>
        <select className="cn-field" value={shown} onChange={(e) => send(e.target.value)}>
          {(shown === "" || !pin.required) && <option value="">(default)</option>}
          {Object.entries(choices).map(([value, word]) => (
            <option key={value} value={value}>
              {word}
            </option>
          ))}
        </select>
      </label>
    );
  return (
    <label className="cn-brain-field">
      <span>{label}</span>
      <input
        className="cn-field"
        value={draft.text}
        placeholder={pin.required ? "needed" : "(default)"}
        aria-invalid={said !== undefined}
        list={KEYS.has(pin.name) ? list : undefined}
        onChange={(e) => draft.type(e.target.value)}
        onBlur={() => send(draft.text)}
        onKeyDown={(e) => {
          if (e.key === "Enter") send(draft.text);
          if (e.key === "Escape") {
            draft.drop();
            setWrong(undefined);
          }
        }}
      />
      {KEYS.has(pin.name) && (
        <datalist id={list}>
          {keys.map((k) => (
            <option key={k} value={k} />
          ))}
        </datalist>
      )}
      {said !== undefined && (
        <small role="alert" className="cn-graph-error">
          {said}
        </small>
      )}
    </label>
  );
}

/** A constant as someone would type it. */
function rawText(input: Extract<Input, { Value: unknown }>): string {
  const value = input.Value;
  return "Bool" in value ? String(value.Bool) : literalText(value);
}
