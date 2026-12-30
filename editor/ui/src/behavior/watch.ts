// What an actor did, from `ai.history` (M23b 23b.4, ADR-0304 E4 and E7): what ran at a moment, what
// each step did last by then, and what the actor knew. Pure: the engine records, this only looks.
import type { Brain, Card } from "./brain";
import { plain } from "./words";

/** One thing an actor did. */
export interface Entry {
  tick: number;
  last_tick: number;
  times: number;
  /** The step's number. */
  node: number;
  kind: string;
  name: string;
  event: string;
  child: number | null;
  scores: number[];
  why: string;
}
/** A blackboard value: `"None"`, or its type and value (`{ Float: 0.5 }`). */
export type Known = string | Record<string, unknown>;

/** A tick at which something changed for an actor. */
export interface Moment {
  tick: number;
  running: number[];
  did: Entry[];
  learned: { key: string; was: Known; now: Known }[];
}
/** `ai.history`'s answer. */
export interface History {
  tick: number;
  entries: Entry[];
  moments: Moment[];
  knows: Record<string, Known>;
}

/** An actor at a moment. */
export interface Frame {
  tick: number;
  /** The numbers of the steps that run. */
  running: ReadonlySet<number>;
  /** What each step did last, by its number. */
  last: ReadonlyMap<number, Entry>;
  knows: Record<string, Known>;
  /** The latest things it did, newest first. */
  lately: Entry[];
}

const LATELY = 8;
const unset = (value: Known) => value === "None" || (typeof value === "object" && "None" in value);

/** How long nothing may run before it counts: a tree that is done starts over a tick later. */
const BREATH_TICKS = 3;

/** `history` without the ticks between two rounds of the tree: what happened there goes to the next. */
export function settled(history: History): History {
  const moments: Moment[] = [];
  let before: Moment | undefined;
  for (const [i, m] of history.moments.entries()) {
    const joined =
      before === undefined ? m : { ...m, did: [...before.did, ...m.did], learned: [...before.learned, ...m.learned] };
    const until = history.moments[i + 1]?.tick ?? history.tick;
    before = joined.running.length === 0 && until - m.tick < BREATH_TICKS ? joined : undefined;
    if (before === undefined) moments.push(joined);
  }
  // The latest is still going on: the moment before stays shown, with what came since.
  const last = moments.at(-1);
  if (before !== undefined)
    moments.splice(-1, 1, {
      ...before,
      running: last?.running ?? [],
      did: [...(last?.did ?? []), ...before.did],
      learned: [...(last?.learned ?? []), ...before.learned],
    });
  return { ...history, moments };
}

/** The actor now, or as it was at moment `at` (counted from the oldest). */
export function frameOf(history: History, at?: number): Frame {
  const index = at ?? history.moments.length - 1;
  const moment = history.moments[index];
  const until = history.moments.slice(0, index + 1);
  const did = at === undefined ? history.entries : until.flatMap((m) => m.did);
  const inOrder = [...did].sort((a, b) => a.last_tick - b.last_tick);
  const knows = new Map(Object.entries(history.knows));
  for (const later of history.moments.slice(index + 1).reverse())
    for (const { key, was } of [...later.learned].reverse()) {
      if (unset(was)) knows.delete(key);
      else knows.set(key, was);
    }
  return {
    tick: at === undefined ? history.tick : (moment?.tick ?? history.tick),
    running: new Set(moment?.running),
    last: new Map(inOrder.map((e) => [e.node, e])),
    knows: Object.fromEntries(knows),
    lately: inOrder.reverse().slice(0, LATELY),
  };
}

/** A frame on the brain's cards: by node id, as the brain that ran numbered them. */
export interface Lit {
  running: ReadonlySet<string>;
  /** What each step of the brain did last. */
  last: ReadonlyMap<string, Entry>;
  /** The last score of each card that one is picked from. */
  scores: ReadonlyMap<string, number>;
}

/** `frame` on `brain`; `order` is the brain that ran. */
export function litOf(frame: Frame, brain: Brain, order: readonly string[]): Lit {
  const id = (node: number) => order[node] ?? "";
  const last = new Map([...frame.last].map(([node, entry]) => [id(node), entry]));
  const scores = new Map<string, number>();
  for (const card of Object.values(brain.cards))
    last.get(card.id)?.scores.forEach((score, i) => {
      const child = card.children[i];
      if (child !== undefined) scores.set(child, score);
    });
  return { running: new Set([...frame.running].map(id)), last, scores };
}

/** Whether `card`'s step runs. */
export const runs = (card: Card, lit: Lit | undefined): boolean => lit?.running.has(card.id) ?? false;

/** `failed: it can't get in range`. */
export const didWhat = (entry: Entry): string => {
  if (entry.event === "chose") return `chose ${entry.child ?? "nothing"}`;
  return entry.why === "" ? entry.event : `${entry.event}: ${entry.why}`;
};

/** A known value in words; `names` gives actors' names by id. */
export function knownText(value: Known, names: Readonly<Record<string, string>>): string {
  if (typeof value === "string") return value === "None" ? "not set" : value;
  const inner = Object.values(value)[0];
  if (typeof inner === "boolean") return inner ? "yes" : "no";
  if (typeof inner === "number") return String(Number(inner.toFixed(2)));
  if (typeof inner === "string") return "Entity" in value ? (names[inner] ?? "someone") : plain(inner);
  return JSON.stringify(inner);
}

/** `now`, `0.4 s ago`. */
export const ago = (ticks: number, hz = 60): string => (ticks <= 0 ? "now" : `${(ticks / hz).toFixed(1)} s ago`);
