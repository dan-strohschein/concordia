// The side panel of a brain's tab: the picked card's parts with their names, notes and settings,
// or, with nothing picked, what the brain remembers. In a graph file they can be changed.
import { useState } from "react";

import type { EditorSession } from "../engine/session";
import type { GraphEdit, Library } from "../graph/model";
import { Button } from "../ui/Button";
import { DraftField } from "../ui/Field";
import type { BrainGraph, Card, Part } from "./brain";
import { setLabel } from "./edit";
import { Factors } from "./Factors";
import { factorsOf } from "./factorEdits";
import { KeysPanel } from "./KeysPanel";
import { PinField } from "./PinField";
import { opName, settings, valueText } from "./words";

/** What the panel can do to a brain that can be edited. */
export interface Editing {
  library: Library;
  onEdit: (edits: GraphEdit[]) => void;
  onRemoveGuard: (guard: Part) => void;
  /** Buttons for the whole card. */
  actions: React.ReactNode;
}

function Rows({ rows }: { rows: [string, string][] }) {
  return (
    <dl className="cn-brain-rows">
      {rows.map(([name, value]) => (
        <div key={name}>
          <dt>{name}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** A note's box: leaving it saves it. */
function NoteField({ note, onCommit }: { note: string; onCommit: (note: string) => void }) {
  const [draft, setDraft] = useState<{ base: string; text: string }>();
  const text = draft?.base === note ? draft.text : note;
  return (
    <label className="cn-brain-field">
      <span>Note</span>
      <textarea
        className="cn-field"
        rows={2}
        value={text}
        onChange={(e) => setDraft({ base: note, text: e.target.value })}
        onBlur={() => {
          setDraft(undefined);
          if (text.trim() !== note) onCommit(text);
        }}
        onKeyDown={(e) => e.key === "Escape" && setDraft(undefined)}
      />
    </label>
  );
}

function PartFields({ part, graph, editing }: { part: Part; graph: BrainGraph; editing: Editing }) {
  const inputs = graph.nodes[part.id]?.inputs ?? {};
  const pins = editing.library[part.op]?.inputs ?? [];
  const known = new Set(pins.map((p) => p.name));
  // A score's curves have their own panel; other values worked out are shown.
  const curves = new Set(factorsOf(graph, part.id).map((f) => f.pin));
  const linked = Object.entries(inputs).filter(([pin, input]) => "Link" in input || !known.has(pin));
  const linkedPins = new Set(linked.map(([pin]) => pin));
  return (
    <>
      {/* An option has a name of its own among its settings. */}
      {part.op !== "behavior.option" && (
        <label className="cn-brain-field">
          <span>Name</span>
          <DraftField
            label={`Name of ${part.words}`}
            shown={part.name ?? ""}
            placeholder={part.words}
            parse={(text) => text.trim()}
            onCommit={(name) => editing.onEdit([setLabel(part.id, String(name), part.note ?? "")])}
          />
        </label>
      )}
      {pins
        .filter((pin) => !linkedPins.has(pin.name))
        .map((pin) => (
          <PinField
            key={`${part.id} ${pin.name}`}
            node={part.id}
            pin={pin}
            input={inputs[pin.name]}
            keys={(graph.variables ?? []).map((v) => v.name)}
            onEdit={editing.onEdit}
          />
        ))}
      <Rows
        rows={linked
          .filter(([pin]) => !curves.has(pin))
          .map(([pin, input]) => [opName(`.${pin}`), valueText(graph.nodes, input)])}
      />
      <NoteField
        key={part.id}
        note={part.note ?? ""}
        onCommit={(note) => editing.onEdit([setLabel(part.id, part.name ?? "", note)])}
      />
    </>
  );
}

function PartDetails({
  session,
  part,
  graph,
  editing,
  guard = false,
}: {
  session: EditorSession;
  part: Part;
  graph: BrainGraph;
  editing: Editing | undefined;
  guard?: boolean;
}) {
  const fields = editing?.library[part.op] !== undefined;
  return (
    <section aria-label={part.name ?? part.words}>
      <h3>
        {part.name ?? part.words}
        <i>{part.number}</i>
      </h3>
      <p className="cn-brain-kind">{part.name === undefined ? opName(part.op) : part.words}</p>
      {editing !== undefined && fields ? (
        <PartFields part={part} graph={graph} editing={editing} />
      ) : (
        <>
          {part.note !== undefined && <p className="cn-brain-note-text">{part.note}</p>}
          <Rows rows={settings(graph.nodes, part.op, graph.nodes[part.id]?.inputs ?? {})} />
        </>
      )}
      {part.op === "behavior.option" && (
        <Factors session={session} graph={graph} option={part.id} library={editing?.library} onEdit={editing?.onEdit} />
      )}
      {editing !== undefined && guard && part.op !== "behavior.option" && (
        <Button aria-label={`Take off ${part.name ?? part.words}`} onClick={() => editing.onRemoveGuard(part)}>
          Take off
        </Button>
      )}
    </section>
  );
}

interface Props {
  session: EditorSession;
  path: string;
  graph: BrainGraph;
  card: Card | undefined;
  /** What the watched actor knows and did. */
  watched?: React.ReactNode;
  /** Absent for a brain that opens only to look at. */
  editing?: Editing | undefined;
}

export function BrainDetails({ session, path, graph, card, watched, editing }: Props) {
  if (card === undefined) {
    return (
      <aside className="cn-brain-details" aria-label="Brain details">
        {watched}
        <KeysPanel session={session} path={path} graph={graph} onEdit={editing?.onEdit} />
      </aside>
    );
  }
  return (
    <aside className="cn-brain-details" aria-label="Step details">
      {editing !== undefined && <div className="cn-brain-actions">{editing.actions}</div>}
      {card.problems.map((p) => (
        <p key={p} className="cn-graph-error" role="note">
          {p}
        </p>
      ))}
      <PartDetails session={session} part={card.step} graph={graph} editing={editing} />
      {card.guards.length > 0 && <h4>On top of it</h4>}
      {card.guards.map((g) => (
        <PartDetails key={g.id} session={session} part={g} graph={graph} editing={editing} guard />
      ))}
    </aside>
  );
}
