// The steps a brain can be made of (M23b 23b.2): click one to add it by the picked card, or drag it
// to where it goes. The list is the engine's (`graph.list_nodes`).
import { useMemo, useState } from "react";

import type { Library } from "../graph/model";
import { Icon } from "../icons/Icon";
import "../ui/styles";
import { colourOf } from "./brain";
import { isGuard } from "./edit";
import { opName } from "./words";

/** A palette drag carries the op under this type. */
export const STEP_DRAG = "application/x-concordia-step";
/** Made by the editor where they are needed. */
const HIDDEN = new Set(["behavior.root", "behavior.option"]);

/** The steps matching `query`, by group. */
export function paletteOf(library: Library, query: string): [string, string[]][] {
  const q = query.trim().toLowerCase();
  const ops = Object.keys(library)
    .filter((op) => op.startsWith("behavior.") && !HIDDEN.has(op))
    .filter((op) => `${opName(op)} ${library[op]?.docs}`.toLowerCase().includes(q))
    .sort((a, b) => Number(named(b, q)) - Number(named(a, q)) || a.localeCompare(b));
  const groupOf = (op: string) =>
    isGuard(library[op]) ? "On top of a step" : library[op]?.exec_out.length ? "Choosing and ordering" : "Doing";
  return ["Choosing and ordering", "Doing", "On top of a step"]
    .map((group): [string, string[]] => [group, ops.filter((op) => groupOf(op) === group)])
    .filter(([, of]) => of.length > 0);
}

/** Steps found by name come before those only described that way. */
const named = (op: string, q: string) => opName(op).toLowerCase().includes(q);

export function Palette({ library, onAdd }: { library: Library; onAdd: (op: string) => void }) {
  const [query, setQuery] = useState("");
  const groups = useMemo(() => paletteOf(library, query), [library, query]);
  return (
    <div className="cn-graph-palette">
      <input
        role="searchbox"
        aria-label="Add a step"
        className="cn-field"
        placeholder="Add a step…"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />
      <div className="cn-graph-options" role="group" aria-label="Steps">
        {groups.map(([group, ops]) => (
          <div key={group} role="group" aria-label={group} className="cn-brain-group">
            <h4>{group}</h4>
            {ops.map((op) => (
              <button
                key={op}
                type="button"
                title={library[op]?.docs}
                className="cn-graph-option"
                draggable
                onDragStart={(e) => {
                  e.dataTransfer.setData(STEP_DRAG, op);
                  e.dataTransfer.effectAllowed = "copy";
                }}
                onClick={() => onAdd(op)}
                style={{ "--node": `var(--n-${colourOf(op)})` } as React.CSSProperties}
              >
                <Icon name="grip" size={14} />
                <span>{opName(op)}</span>
              </button>
            ))}
          </div>
        ))}
        {groups.length === 0 && <p className="cn-graph-palette-hint">No step like that</p>}
      </div>
    </div>
  );
}
