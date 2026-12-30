// Where a dragged card lands (M23b 23b.2, E5): onto a step that takes others, or in the gap between
// two steps. The tree arranges itself, so a drop means an order or a parent, never a position.
import { below, type Brain } from "./brain";
import type { Slot } from "./edit";
import { ACROSS, CARD_WIDTH, type Place } from "./layout";

/** How far from a gap a drop still counts. */
const REACH = 90;

/** A slot, and the line that marks it. */
export interface Drop extends Slot {
  mark: { x: number; y: number };
}

/** The nearest place for the card `dragged`, whose middle is over `point`; none: it goes back. */
export function dropAt(
  brain: Brain,
  at: Readonly<Record<string, Place>>,
  holds: (id: string) => boolean,
  dragged: string,
  point: { x: number; y: number },
): Drop | undefined {
  const own = new Set([dragged, ...below(brain.cards, dragged)]);
  const parents = Object.keys(at).filter((id) => !own.has(id) && holds(id));
  let best: { drop: Drop; far: number } | undefined;
  for (const id of parents) {
    const place = at[id];
    const children = brain.cards[id]?.children ?? [];
    const shown = children.map((c) => at[c]);
    if (place === undefined) continue;
    const over =
      point.x >= place.x && point.x <= place.x + CARD_WIDTH && point.y >= place.y && point.y <= place.y + place.height;
    const x = place.x + CARD_WIDTH + ACROSS;
    const last = shown.at(-1);
    const end = last === undefined ? place.y : last.y + last.height + 7;
    if (over) return { parent: id, index: children.length, mark: { x, y: end } };
    // A folded step's children are hidden: only dropping on it reaches them.
    if (shown.some((p) => p === undefined)) continue;
    const gaps = shown.map((p) => (p?.y ?? 0) - 7).concat(end);
    gaps.forEach((y, index) => {
      const far = Math.hypot(Math.max(0, Math.abs(point.x - x - CARD_WIDTH / 2) - CARD_WIDTH / 2), point.y - y);
      if (far <= REACH && (best === undefined || far < best.far))
        best = { drop: { parent: id, index, mark: { x, y } }, far };
    });
  }
  return best?.drop;
}
