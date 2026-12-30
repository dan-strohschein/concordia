// A brain's card (M23b 23b.1): what guards the step on top, then its name or what it does, and the
// number `ai.history` gives it.
import { Handle, Position, type Node, type NodeProps } from "@xyflow/react";
import { createContext, useContext } from "react";

import { Icon } from "../icons/Icon";
import "../ui/styles";
import { type Card, colourOf, type Part, titleOf } from "./brain";
import { didWhat, type Lit, runs } from "./watch";

/** Folds or unfolds a card's branch. */
export const FoldContext = createContext<(id: string) => void>(() => undefined);

/** The actor watched, on this brain. */
export const LitContext = createContext<Lit | undefined>(undefined);

export interface CardData extends Record<string, unknown> {
  card: Card;
  /** How many cards its fold hides (0: open). */
  hidden: number;
  loose: boolean;
  /** Whether a search is on and this card doesn't match it. */
  dim: boolean;
}

const noteOf = (parts: readonly Part[]) =>
  parts
    .map((p) => p.note)
    .filter((n) => n !== undefined)
    .join("\n\n");

function Guard({ part, score }: { part: Part; score?: number | undefined }) {
  return (
    <div className="cn-brain-guard" title={part.words}>
      <span>{part.name ?? part.words}</span>
      <i>{part.op === "behavior.option" ? score?.toFixed(2) : part.number}</i>
    </div>
  );
}

export function BrainCard({ data, selected }: NodeProps<Node<CardData>>) {
  const { card, hidden, loose, dim } = data;
  const fold = useContext(FoldContext);
  const lit = useContext(LitContext);
  const last = lit?.last.get(card.id);
  const score = lit?.scores.get(card.id);
  const note = noteOf([...card.guards, card.step]);
  const title = titleOf(card);
  return (
    <div
      className="cn-brain-card"
      data-testid={`brain-card-${card.id}`}
      data-number={card.step.number}
      data-selected={selected === true}
      data-state={card.problems.length > 0 ? "invalid" : "idle"}
      data-loose={loose}
      data-dim={dim}
      data-running={runs(card, lit)}
      data-last={last?.event}
      data-folds={card.children.length > 0}
      style={{ "--node": `var(--n-${colourOf(card.step.op)})` } as React.CSSProperties}
    >
      <Handle type="target" position={Position.Left} isConnectable={false} className="cn-brain-end" />
      {card.guards.map((g) => (
        <Guard key={g.id} part={g} score={score} />
      ))}
      <div
        className="cn-brain-title"
        title={last === undefined ? card.step.words : `${card.step.words}\n${didWhat(last)}`}
      >
        <b>{title}</b>
        {note !== "" && (
          <span className="cn-brain-note" title={note}>
            <Icon name="question" size={13} label={`${title} has a note`} />
          </span>
        )}
        <i>{card.step.number}</i>
      </div>
      {card.problems.length > 0 && (
        <div className="cn-brain-problem" role="note" title={card.problems.join("\n")}>
          {card.problems[0]}
        </div>
      )}
      {score !== undefined && (
        <span className="cn-watch-score" style={{ width: `${Math.min(Math.max(score, 0), 1) * 100}%` }} />
      )}
      {card.children.length > 0 && (
        <button
          type="button"
          className="nodrag cn-brain-fold"
          aria-expanded={hidden === 0}
          aria-label={`${hidden === 0 ? "Fold" : "Unfold"} ${title}`}
          onClick={(e) => {
            e.stopPropagation();
            fold(card.id);
          }}
        >
          {hidden === 0 ? <Icon name="stepBack" size={10} /> : `+${hidden}`}
        </button>
      )}
      <Handle type="source" position={Position.Right} isConnectable={false} className="cn-brain-end" />
    </div>
  );
}
