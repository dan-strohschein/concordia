// What a watched actor knows and did lately (M23b 23b.4), over the brain's own details.
import type { Brain } from "./brain";
import { titleOf } from "./brain";
import { ago, didWhat, type Frame, knownText } from "./watch";
import { plain } from "./words";

interface Props {
  frame: Frame;
  brain: Brain;
  /** The brain that ran, so numbers find their steps. */
  order: readonly string[];
  names: Readonly<Record<string, string>>;
  onPick: (card: string) => void;
}

export function WatchDetails({ frame, brain, order, names, onPick }: Props) {
  const known = Object.entries(frame.knows);
  const cardOf = (node: number) => {
    const id = order[node];
    return Object.values(brain.cards).find((c) => c.id === id || c.guards.some((g) => g.id === id));
  };
  return (
    <section aria-label="What it knows">
      <h3>What it knows</h3>
      {known.length === 0 ? (
        <p className="cn-brain-kind">Nothing yet.</p>
      ) : (
        <dl className="cn-brain-rows">
          {known.map(([key, value]) => (
            <div key={key}>
              <dt>{plain(key)}</dt>
              <dd>{knownText(value, names)}</dd>
            </div>
          ))}
        </dl>
      )}
      <p className="cn-brain-kind">Places aren't shown.</p>
      <h3>Lately</h3>
      <ul className="cn-watch-lately" aria-label="Lately">
        {frame.lately.map((e) => {
          const card = cardOf(e.node);
          const chosen = e.event === "chose" ? brain.cards[card?.children[e.child ?? -1] ?? ""] : undefined;
          const title = card === undefined ? e.name || plain(e.kind) : titleOf(card);
          return (
            <li key={`${e.node} ${e.event} ${e.why} ${e.child}`}>
              <button type="button" disabled={card === undefined} onClick={() => card && onPick(card.id)}>
                <b>{title}</b>
                <span>
                  {chosen === undefined ? didWhat(e) : `chose “${titleOf(chosen)}”`}
                  {e.times > 1 ? ` (${e.times} times)` : ""}
                </span>
                <i>{ago(frame.tick - e.last_tick)}</i>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
