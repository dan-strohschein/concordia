// “Try it” (M23b 23b.3): asks a position query for an actor in play (`ai.query_run`) and shows every
// point from above, with its score or why it was dropped. Nothing in play changes.
import { useState } from "react";

import type { EditorSession } from "../engine/session";
import { Button } from "../ui/Button";
import { mapOf, type Tried } from "./query";
import { useActors } from "./useActors";

const SIZE = 260;
const say = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function TryQuery({ session, path }: { session: EditorSession; path: string }) {
  const actors = useActors(session);
  const [actor, setActor] = useState("");
  const [tried, setTried] = useState<Tried>();
  const [why, setWhy] = useState<string>();
  const [over, setOver] = useState<number>();
  const chosen = actors.some((a) => a.id === actor) ? actor : (actors[0]?.id ?? "");
  const run = () =>
    session.call<Tried>("ai.query_run", { entity: chosen, query: path, limit: 2000 }).then(
      (r) => {
        setTried(r);
        setWhy(undefined);
      },
      (e: unknown) => {
        setTried(undefined);
        setWhy(say(e));
      },
    );
  const points = tried === undefined ? [] : mapOf(tried.points, SIZE);
  const best = tried?.best?.index;
  const told = points.find((p) => p.index === (over ?? best));
  return (
    <section aria-label="Try it">
      <h3>Try it</h3>
      {actors.length === 0 ? (
        <p className="cn-brain-kind">Press Play, then pick an actor to ask for. Nothing in play changes.</p>
      ) : (
        <div className="cn-form-add">
          <select className="cn-field" aria-label="Actor" value={chosen} onChange={(e) => setActor(e.target.value)}>
            {actors.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name}
              </option>
            ))}
          </select>
          <Button variant="primary" onClick={() => void run()}>
            Try it
          </Button>
        </div>
      )}
      {why !== undefined && (
        <p role="alert" className="cn-graph-error">
          {why}
        </p>
      )}
      {tried !== undefined && (
        <>
          <p role="status">
            {tried.made} points, {tried.dropped} dropped.{" "}
            {tried.best === null
              ? "None is left, so the step fails."
              : `The best scores ${tried.best.score.toFixed(2)}.`}
          </p>
          <svg className="cn-try-map" viewBox={`0 0 ${SIZE} ${SIZE}`} role="img" aria-label="Points from above">
            {points.map((p) => (
              <circle
                key={p.index}
                cx={p.x}
                cy={p.y}
                r={p.index === best ? 7 : 4}
                data-state={p.index === best ? "best" : p.dropped === null ? "kept" : "dropped"}
                style={p.dropped === null ? { opacity: 0.25 + 0.75 * p.score } : undefined}
                onPointerEnter={() => setOver(p.index)}
                onPointerLeave={() => setOver(undefined)}
              />
            ))}
          </svg>
          {told !== undefined && (
            <p className="cn-brain-kind">
              Point {told.index + 1}: {told.dropped === null ? `scores ${told.score.toFixed(2)}` : told.dropped}
            </p>
          )}
        </>
      )}
    </section>
  );
}
