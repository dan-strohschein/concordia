// The side panel of a brain's tab (M23b 23b.1): the picked card's parts with their notes and
// settings, or, with nothing picked, what the brain remembers.
import type { BrainGraph, Card, Part } from "./brain";
import { opName, plain, settings } from "./words";

const TYPES: Record<string, string> = {
  bool: "yes or no",
  i32: "whole number",
  f32: "number",
  String: "text",
  Vec3: "place",
  EntityId: "someone or something",
};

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

function PartDetails({ part, graph }: { part: Part; graph: BrainGraph }) {
  const rows = settings(graph.nodes, part.op, graph.nodes[part.id]?.inputs ?? {});
  return (
    <section aria-label={part.name ?? part.words}>
      <h3>
        {part.name ?? part.words}
        <i>{part.number}</i>
      </h3>
      <p className="cn-brain-kind">{part.name === undefined ? opName(part.op) : part.words}</p>
      {part.note !== undefined && <p className="cn-brain-note-text">{part.note}</p>}
      <Rows rows={rows} />
    </section>
  );
}

export function BrainDetails({ graph, card }: { graph: BrainGraph; card: Card | undefined }) {
  if (card === undefined) {
    const keys = (graph.variables ?? []).map((v): [string, string] => [plain(v.name), TYPES[v.ty] ?? v.ty]);
    return (
      <aside className="cn-brain-details" aria-label="Brain details">
        <h3>What it remembers</h3>
        {keys.length === 0 ? <p className="cn-brain-kind">Nothing yet.</p> : <Rows rows={keys} />}
      </aside>
    );
  }
  return (
    <aside className="cn-brain-details" aria-label="Step details">
      {card.problems.map((p) => (
        <p key={p} className="cn-graph-error" role="note">
          {p}
        </p>
      ))}
      <PartDetails part={card.step} graph={graph} />
      {card.guards.length > 0 && <h4>On top of it</h4>}
      {card.guards.map((g) => (
        <PartDetails key={g.id} part={g} graph={graph} />
      ))}
    </aside>
  );
}
