// My Blueprint (M20 20.12, ADR-0422), as Unreal lays it out: Graphs (the AnimGraph, then each State
// Machine) and Variables (the graph's parameters). Variables add by kind, rename (the engine
// rewrites every reference), set their default and delete (refused while something reads them).
import { useState } from "react";

import { Icon } from "../icons/Icon";
import { Button } from "../ui/Button";
import { DraftField } from "../ui/Field";
import { dropdown, MenuList } from "../ui/Menu";
import "../ui/styles";
import {
  type AnimGraph,
  type AnimGraphEdit,
  freshName,
  freshParameter,
  isName,
  machines,
  type Parameter,
  parameterKind,
} from "./graphModel";

/** The graph shown in the centre: the AnimGraph, or a state machine's (20.13). */
export const ANIM_GRAPH = "AnimGraph";

interface Props {
  graph: AnimGraph;
  /** The graph the centre shows. */
  open: string;
  onOpen: (graph: string) => void;
  /** The variable selected (its Details show), if any. */
  selected?: string | undefined;
  onSelect: (variable: string) => void;
  apply: (edits: AnimGraphEdit[]) => void;
}

const KINDS = ["Float", "Int", "Bool", "Trigger"] as const;

export function MyBlueprint({ graph, open, onOpen, selected, onSelect, apply }: Props) {
  const [adding, setAdding] = useState(false);
  const add = (kind: (typeof KINDS)[number]) => {
    const name = freshName(graph, `new_${kind.toLowerCase()}`);
    apply([{ AddParameter: { name, value: freshParameter(kind) } }]);
    onSelect(name);
  };
  return (
    <div className="cn-anim-blueprint" aria-label="My Blueprint">
      <div className="cn-anim-pane-title">My Blueprint</div>
      <section aria-label="Graphs">
        <div className="cn-anim-section">Graphs</div>
        <ul className="cn-anim-list" role="listbox" aria-label="Graphs">
          {[ANIM_GRAPH, ...machines(graph)].map((g) => (
            <li key={g} role="option" aria-selected={g === open} className="cn-anim-list-row" onClick={() => onOpen(g)}>
              <Icon name="graph" size={12} />
              <span>{g}</span>
            </li>
          ))}
        </ul>
      </section>
      <section aria-label="Variables">
        <div className="cn-anim-section">
          Variables
          <span className="cn-anim-spacer" />
          <div style={{ position: "relative" }}>
            <Button aria-label="Add Variable" title="Add Variable" onClick={() => setAdding(!adding)}>
              <Icon name="add" size={12} />
            </Button>
            {adding && (
              <MenuList
                label="Add Variable"
                items={KINDS.map((kind) => ({ label: kind, run: () => add(kind) }))}
                style={dropdown}
                onDone={() => setAdding(false)}
              />
            )}
          </div>
        </div>
        {Object.keys(graph.parameters).length === 0 && <p className="cn-anim-hint">No variables yet.</p>}
        <ul className="cn-anim-list" role="listbox" aria-label="Variables">
          {Object.entries(graph.parameters)
            .sort(([a], [b]) => a.localeCompare(b))
            .map(([name, value]) => (
              <li
                key={name}
                role="option"
                aria-selected={name === selected}
                className="cn-anim-list-row"
                onClick={() => onSelect(name)}
              >
                <span className="cn-anim-var-kind" data-kind={parameterKind(value).toLowerCase()} />
                <span>{name}</span>
                <span className="cn-anim-spacer" />
                <span className="cn-anim-hint">{parameterKind(value)}</span>
              </li>
            ))}
        </ul>
      </section>
    </div>
  );
}

/** A variable's Details: its name, default and Delete. */
export function VariableDetails({
  graph,
  name,
  apply,
  onRenamed,
}: {
  graph: AnimGraph;
  name: string;
  apply: (edits: AnimGraphEdit[]) => void;
  onRenamed: (to: string) => void;
}) {
  const value = graph.parameters[name];
  if (value === undefined) return <p className="cn-anim-hint">Select a node or a variable.</p>;
  const kind = parameterKind(value);
  const set = (v: Parameter) => apply([{ SetParameter: { name, value: v } }]);
  return (
    <div className="cn-anim-details" aria-label={`Variable ${name}`}>
      <div className="cn-anim-section">Variable</div>
      <label className="cn-anim-setting">
        <span>Name</span>
        <DraftField
          label="Variable Name"
          shown={name}
          parse={(t) => {
            const to = t.trim();
            return isName(to) && !(to in graph.parameters) && !(to in graph.nodes) ? to : undefined;
          }}
          onCommit={(to) => {
            apply([{ RenameParameter: { name, to: String(to) } }]);
            onRenamed(String(to));
          }}
        />
      </label>
      <div className="cn-anim-setting">
        <span>Type</span>
        <span>{kind}</span>
      </div>
      {kind !== "Trigger" && (
        <label className="cn-anim-setting">
          <span>Default Value</span>
          {kind === "Bool" ? (
            <input
              type="checkbox"
              aria-label="Default Value"
              checked={(value as { Bool: boolean }).Bool}
              onChange={(e) => set({ Bool: e.target.checked })}
            />
          ) : (
            <DraftField
              label="Default Value"
              shown={String(kind === "Float" ? (value as { Float: number }).Float : (value as { Int: number }).Int)}
              parse={(t) => {
                const n = Number(t);
                if (!Number.isFinite(n) || t.trim() === "") return undefined;
                return kind === "Int" ? (Number.isInteger(n) ? n : undefined) : n;
              }}
              onCommit={(n) => set(kind === "Float" ? { Float: Number(n) } : { Int: Number(n) })}
            />
          )}
        </label>
      )}
      <Button onClick={() => apply([{ RemoveParameter: { name } }])}>
        <Icon name="close" size={12} /> Delete
      </Button>
    </div>
  );
}
