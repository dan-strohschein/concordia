// One setting of a step (M23b 23b.2): typed text is checked before it is sent, and stays, with the
// reason, while it is wrong.
import { useId, useState } from "react";

import type { GraphEdit, Input, PinDef } from "../graph/model";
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
  const [draft, setDraft] = useState<{ base: string; text: string }>();
  const [wrong, setWrong] = useState<string>();
  const list = useId();
  const label = opName(`.${pin.name}`);
  const text = draft?.base === shown ? draft.text : shown;

  const send = (next: string) => {
    setDraft(undefined);
    setWrong(undefined);
    if (next === shown) return;
    if (next.trim() === "" && !pin.required) return onEdit([{ Disconnect: { to: node, to_pin: pin.name } }]);
    const read = readValue(pin.ty, next);
    if ("value" in read) return onEdit([{ SetValue: { node, pin: pin.name, value: read.value } }]);
    setDraft({ base: shown, text: next });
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
        value={text}
        placeholder={pin.required ? "needed" : "(default)"}
        aria-invalid={wrong !== undefined}
        list={KEYS.has(pin.name) ? list : undefined}
        onChange={(e) => setDraft({ base: shown, text: e.target.value })}
        onBlur={() => send(text)}
        onKeyDown={(e) => {
          if (e.key === "Enter") send(text);
          if (e.key === "Escape") {
            setDraft(undefined);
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
      {wrong !== undefined && (
        <small role="alert" className="cn-graph-error">
          {wrong}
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
