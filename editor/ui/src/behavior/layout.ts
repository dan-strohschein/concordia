// Where a brain's cards stand (M23b 23b.1, E1 and E5): left to right, each step's children top to
// bottom in the order they are tried. The tree arranges itself, so no file holds a position.
import type { Brain, Card } from "./brain";

export const CARD_WIDTH = 216;
const TITLE = 40;
const ROW = 24;
const PROBLEM = 26;
export const ACROSS = 64;
const DOWN = 14;
/** The gap above the steps linked to nothing, with room for their heading. */
export const LOOSE_GAP = 84;

/** A placed card's corner and height. */
export interface Place {
  x: number;
  y: number;
  height: number;
}

/** A card's height: its title, a row for each guard, and one for a problem. */
export const heightOf = (card: Card): number =>
  TITLE + card.guards.length * ROW + (card.problems.length > 0 ? PROBLEM : 0);

/** Places every card not hidden under a folded one. The same brain always looks the same. */
export function layout(brain: Brain, folded: ReadonlySet<string>): Record<string, Place> {
  const at: Record<string, Place> = {};
  /** Places `id`'s branch from `top` down; gives the first free line below it. */
  const branch = (id: string, depth: number, top: number): number => {
    const card = brain.cards[id];
    if (card === undefined) return top;
    const height = heightOf(card);
    const x = depth * (CARD_WIDTH + ACROSS);
    const children = folded.has(id) ? [] : card.children;
    let bottom = top;
    for (const child of children) bottom = branch(child, depth + 1, bottom);
    const [first, last] = [at[children[0] ?? ""], at[children.at(-1) ?? ""]];
    if (first === undefined || last === undefined) {
      at[id] = { x, y: top, height };
      return top + height + DOWN;
    }
    const y = Math.max(top, (first.y + last.y + last.height - height) / 2);
    at[id] = { x, y, height };
    return Math.max(bottom, y + height + DOWN);
  };
  let bottom = brain.root === undefined ? 0 : branch(brain.root, 0, 0);
  if (brain.loose.length > 0) bottom += LOOSE_GAP;
  for (const id of brain.loose) bottom = branch(id, 0, bottom);
  return at;
}
