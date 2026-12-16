// Details for a State Machine's parts (M20 20.13, ADR-0422). A state: its name, what it plays, Start
// State, its transitions out, Open Graph and Delete. A transition: its condition (a Bool or Trigger
// variable), its advance expression checked live against the graph (`animgraph.validate`), and its
// other fields from the engine's `StateTransition` schema. Each change is one `animgraph.apply`.
import { useEffect, useState } from "react";

import type { Widget } from "../inspector/widgets";
import { LiveRow } from "../material/LiveField";
import { fieldsOf } from "../material/MaterialSettings";
import { Button } from "../ui/Button";
import { DraftField } from "../ui/Field";
import "../ui/styles";
import { type AnimGraph, type AnimGraphDiagnostic, type AnimGraphEdit, isName, parameterKind } from "./graphModel";
import {
  machineOf,
  removeStateEdits,
  removeTransitionEdits,
  ruleOf,
  setTransitionEdit,
  type StateTransition,
} from "./machineModel";
import { ParameterPick } from "./NodeDetails";

/** Fields the transition Details shows itself, not from the schema. */
const OWN_FIELDS = ["from", "to", "condition", "expression"];

/** Unreal's words for the schema's fields, where they differ. */
const LABELS: Record<string, string> = {
  xfade: "Crossfade Duration",
  curve: "Blend Curve",
  priority: "Priority Order",
};

/** How long typing rests before the expression is checked. */
export const CHECK_DELAY_MS = 250;

interface StateProps {
  graph: AnimGraph;
  machine: string;
  state: string;
  apply: (edits: AnimGraphEdit[]) => void;
  onRenamed: (to: string) => void;
  onOpen: () => void;
  onTransition: (index: number) => void;
}

export function StateDetails({ graph, machine, state, apply, onRenamed, onOpen, onTransition }: StateProps) {
  const m = machineOf(graph, machine);
  const node = m?.states[state];
  if (m === undefined || node === undefined) return <p className="cn-anim-hint">Select a state or a transition.</p>;
  const out = m.transitions.map((t, i) => [t, i] as const).filter(([t]) => t.from === state);
  return (
    <div className="cn-anim-details" aria-label={`State ${state}`}>
      <div className="cn-anim-section">State</div>
      <label className="cn-anim-setting">
        <span>Name</span>
        <DraftField
          label="State Name"
          shown={state}
          parse={(t) => {
            const to = t.trim();
            return isName(to) && !(to in m.states) ? to : undefined;
          }}
          onCommit={(to) => {
            apply([{ RenameState: { machine, state, to: String(to) } }]);
            onRenamed(String(to));
          }}
        />
      </label>
      <div className="cn-anim-setting">
        <span>Plays</span>
        <span>{node === "" ? "Nothing yet: open its graph" : node}</span>
      </div>
      <label className="cn-anim-setting" title="The state the machine plays first (Entry's arrow)">
        <span>Start State</span>
        <input
          type="checkbox"
          aria-label="Start State"
          checked={m.start === state}
          disabled={m.start === state}
          onChange={() => apply([{ SetStart: { machine, state } }])}
        />
      </label>
      <div className="cn-anim-section">Transitions out</div>
      {out.length === 0 ? (
        <p className="cn-anim-hint">None: drag from this state&apos;s rim to another state.</p>
      ) : (
        <ul className="cn-anim-list" role="listbox" aria-label="Transitions out">
          {out.map(([t, i]) => (
            <li
              key={i}
              role="option"
              aria-selected={false}
              className="cn-anim-list-row"
              onClick={() => onTransition(i)}
            >
              <span>→ {t.to}</span>
              <span className="cn-anim-spacer" />
              <span className="cn-anim-dim-text">{ruleOf(t)}</span>
            </li>
          ))}
        </ul>
      )}
      <div className="cn-anim-actions">
        <Button onClick={onOpen}>Open Graph</Button>
        <Button onClick={() => apply(removeStateEdits(graph, machine, state))}>Delete</Button>
      </div>
    </div>
  );
}

interface TransitionProps {
  graph: AnimGraph;
  machine: string;
  index: number;
  /** The `StateTransition` schema's widget. */
  widget: Widget;
  apply: (edits: AnimGraphEdit[]) => void;
  /** Checks a graph without writing it (`animgraph.validate`). */
  validate: (graph: AnimGraph) => Promise<AnimGraphDiagnostic[]>;
  onRemoved: () => void;
}

export function TransitionDetails({ graph, machine, index, widget, apply, validate, onRemoved }: TransitionProps) {
  const t = machineOf(graph, machine)?.transitions[index];
  if (t === undefined) return <p className="cn-anim-hint">Select a state or a transition.</p>;
  const set = (change: Partial<StateTransition>) => apply([setTransitionEdit(machine, index, { ...t, ...change })]);
  const conditions = Object.entries(graph.parameters)
    .filter(([, p]) => ["Bool", "Trigger"].includes(parameterKind(p)))
    .map(([n]) => n);
  const rows = fieldsOf(widget)
    .filter((f) => !OWN_FIELDS.includes(f.name))
    .map((f) => ({ ...f, label: LABELS[f.name] ?? f.label }));
  return (
    <div className="cn-anim-details" aria-label={`Transition ${t.from} to ${t.to}`}>
      <div className="cn-anim-section">Transition</div>
      <div className="cn-anim-setting">
        <span>From → To</span>
        <span>
          {t.from} → {t.to}
        </span>
      </div>
      <ParameterPick
        label="Condition"
        doc="A Bool or Trigger variable that must hold for Auto (None: always)"
        value={t.condition ?? ""}
        options={conditions}
        kind="Bool or Trigger"
        optional
        onChange={(v) => set({ condition: v === "" ? null : v })}
      />
      <ExpressionField
        key={`${machine}/${index}/${t.expression ?? ""}`}
        graph={graph}
        machine={machine}
        index={index}
        transition={t}
        validate={validate}
        onCommit={(expression) => set({ expression })}
      />
      {rows.map((f) => (
        <LiveRow
          key={f.name}
          field={f}
          value={(t as unknown as Record<string, unknown>)[f.name]}
          onLive={() => undefined}
          onCommit={(v) => set({ [f.name]: v } as Partial<StateTransition>)}
        />
      ))}
      <div className="cn-anim-actions">
        <Button
          onClick={() => {
            apply(removeTransitionEdits(machine, [index]));
            onRemoved();
          }}
        >
          Delete
        </Button>
      </div>
    </div>
  );
}

/** What the live check says of a draft expression. */
type Check = { state: "idle" | "checking" | "ok" } | { state: "error"; message: string };

/** The advance expression: typed freely, checked against the graph as typing rests, saved on Enter or blur. */
function ExpressionField(props: {
  graph: AnimGraph;
  machine: string;
  index: number;
  transition: StateTransition;
  validate: (graph: AnimGraph) => Promise<AnimGraphDiagnostic[]>;
  onCommit: (expression: string | null) => void;
}) {
  const { graph, machine, index, transition, validate, onCommit } = props;
  const saved = transition.expression ?? "";
  const [draft, setDraft] = useState(saved);
  // The engine's verdict on a draft, kept with the draft it judged.
  const [verdict, setVerdict] = useState<{ draft: string; check: Check }>();
  const typed = draft.trim();
  const check: Check =
    typed === "" ? { state: "idle" } : verdict?.draft === typed ? verdict.check : { state: "checking" };
  useEffect(() => {
    if (typed === "") return;
    let live = true;
    const timer = setTimeout(() => {
      validate(withExpression(graph, machine, index, typed)).then(
        (diagnostics) => {
          const fault = diagnostics.find((d) => d.node === machine && d.transition === index && d.column != null);
          if (live)
            setVerdict({
              draft: typed,
              check: fault === undefined ? { state: "ok" } : { state: "error", message: describe(fault) },
            });
        },
        (e: unknown) => {
          if (live)
            setVerdict({
              draft: typed,
              check: { state: "error", message: e instanceof Error ? e.message : String(e) },
            });
        },
      );
    }, CHECK_DELAY_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [typed, graph, machine, index, validate]);
  const commit = () => {
    const next = draft.trim();
    if (next !== saved) onCommit(next === "" ? null : next);
  };
  return (
    <>
      <label className="cn-anim-setting" title="An advance expression over the variables (e.g. speed > 0.5 && !crouch)">
        <span>Expression</span>
        <input
          aria-label="Expression"
          className="cn-animgraph-expression"
          aria-invalid={check.state === "error"}
          spellCheck={false}
          placeholder="e.g. speed > 0.5"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === "Enter") commit();
            if (e.key === "Escape") setDraft(saved);
          }}
        />
      </label>
      <p className="cn-animgraph-check" role="status" aria-label="Expression check" data-state={check.state}>
        {check.state === "ok"
          ? "✓ Valid"
          : check.state === "error"
            ? check.message
            : check.state === "checking"
              ? "Checking…"
              : ""}
      </p>
    </>
  );
}

/** `graph` with transition `index` of `machine` given `expression`. */
function withExpression(graph: AnimGraph, machine: string, index: number, expression: string): AnimGraph {
  const m = machineOf(graph, machine);
  const node = graph.nodes[machine];
  if (m === undefined || node === undefined || !("StateMachine" in node)) return graph;
  const transitions = m.transitions.map((t, i) => (i === index ? { ...t, expression } : t));
  return { ...graph, nodes: { ...graph.nodes, [machine]: { StateMachine: { ...node.StateMachine, transitions } } } };
}

/** An expression fault in the field's words: `Column 8: expected a value, …` (not the whole graph's prefix). */
export function describe(d: AnimGraphDiagnostic): string {
  if (d.column == null) return d.message;
  const reason = /expression column \d+: (.*)$/s.exec(d.message)?.[1] ?? d.message;
  return `Column ${d.column}: ${reason}`;
}
