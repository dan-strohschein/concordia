// Watches one actor think (M23b 23b.4): asks `ai.history` for it at most ten times a second while
// the tab shows, and steps back through its last minute while play is paused.
import { useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";
import { type Actor, useActors } from "./useActors";
import { useNames } from "./useNames";
import { type Frame, frameOf, type History, settled } from "./watch";

const EVERY_MS = 100;
/** How far back the steps' last results are shown, and how far one can step. */
const LIVE_SECONDS = 3;
const BACK_SECONDS = 60;

/** The last minute, and the moment shown. */
interface Past {
  history: History;
  at: number;
}

export interface Watch {
  /** The actors that use this brain. */
  actors: Actor[];
  /** Every actor's name by its id. */
  names: Record<string, string>;
  /** The actor watched, if any uses this brain. */
  actor: Actor | undefined;
  /** Whether it is still there and uses this brain. */
  there: boolean;
  frame: Frame | undefined;
  /** The moment shown and how many there are; none while it is live. */
  past: { at: number; of: number; ago: number } | undefined;
  error: string | undefined;
  watch: (id: string) => void;
  /** Shows the moment before (-1) or after (1), pausing play first. */
  step: (by: -1 | 1) => void;
  /** Back to what it does now. */
  live: () => void;
}

export function useWatch(session: EditorSession, path: string, active: boolean, selected: string | undefined): Watch {
  const everyone = useActors(session, active);
  const actors = everyone.filter((a) => a.tree === path);
  const [actor, setActor] = useState<Actor>();
  const [followed, setFollowed] = useState<string>();
  const [history, setHistory] = useState<History>();
  const [past, setPast] = useState<Past>();
  const [error, setError] = useState<string>();

  const turnTo = (next: Actor | undefined) => {
    setActor(next);
    setHistory(undefined);
    setPast(undefined);
    setError(undefined);
  };
  // The actor picked in the game is watched; without one, the first. One that is gone stays shown
  // as gone, so the tab never swaps actors by itself.
  const picked = actors.find((a) => a.id === selected);
  if (picked !== undefined && followed !== selected) {
    setFollowed(selected);
    if (picked.id !== actor?.id) turnTo(picked);
  } else if (everyone.length === 0 && active && actor !== undefined) turnTo(undefined);
  else if (actor === undefined && actors[0] !== undefined) turnTo(actors[0]);

  const id = actor?.id;
  const there = actors.some((a) => a.id === id);
  const watching = active && there && past === undefined;
  useEffect(() => {
    if (!watching || id === undefined) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = async () => {
      try {
        const next = await session.call<History>("ai.history", { entity: id, seconds: LIVE_SECONDS });
        if (stopped) return;
        setHistory((now) => (now?.tick === next.tick ? now : settled(next)));
        setError(undefined);
      } catch (e) {
        if (!stopped) setError(e instanceof Error ? e.message : String(e));
      }
      if (!stopped) timer = setTimeout(() => void ask(), EVERY_MS);
    };
    void ask();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [session, id, watching]);

  // Play going on ends a look back.
  useEffect(
    () =>
      session.onEvent((e) => {
        if (e.topic === "sim" && e["method"] !== "sim.pause") setPast(undefined);
      }),
    [session],
  );
  const live = () => setPast(undefined);
  const step = (by: -1 | 1) => {
    if (past !== undefined) {
      const at = past.at + by;
      if (at >= past.history.moments.length) live();
      else if (at >= 0) setPast({ ...past, at });
      return;
    }
    if (by > 0 || id === undefined) return;
    const look = async () => {
      await session.call("sim.pause", {});
      const all = settled(await session.call<History>("ai.history", { entity: id, seconds: BACK_SECONDS }));
      setPast({ history: all, at: Math.max(all.moments.length - 2, 0) });
    };
    look().catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  };

  const from = past?.history ?? history;
  const frame = from === undefined ? undefined : frameOf(from, past?.at);
  const names = useNames(session, everyone, frame?.knows);
  return {
    actors,
    names,
    actor,
    there,
    frame,
    past:
      past === undefined || frame === undefined
        ? undefined
        : { at: past.at, of: past.history.moments.length, ago: past.history.tick - frame.tick },
    error,
    watch: (next) => turnTo(actors.find((a) => a.id === next)),
    step,
    live,
  };
}
