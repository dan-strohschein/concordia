// The strip over a brain's tree while the game plays (M23b 23b.4): whom it shows, and the way back
// through what they decided.
import { Button } from "../ui/Button";
import type { Watch } from "./useWatch";
import { ago } from "./watch";

export function WatchBar({ watch, known }: { watch: Watch; known: boolean }) {
  const { actors, actor, there, past, error } = watch;
  if (actor === undefined) return null;
  const say = !there
    ? "Gone, or it has another brain now"
    : !known
      ? "It runs this brain as it was before. Press Apply to watch it."
      : past === undefined
        ? "As it happens"
        : `${ago(past.ago)}, moment ${past.at + 1} of ${past.of}`;
  return (
    <div className="cn-graph-bar cn-watch" role="group" aria-label="Watching">
      <span>Watching</span>
      <select
        className="cn-field"
        aria-label="Actor watched"
        value={actor.id}
        onChange={(e) => watch.watch(e.target.value)}
      >
        {!there && <option value={actor.id}>{actor.name}</option>}
        {actors.map((a) => (
          <option key={a.id} value={a.id}>
            {a.name}
          </option>
        ))}
      </select>
      <Button
        title="Pauses play and shows the moment before"
        disabled={!known || (past === undefined ? !there : past.at === 0)}
        onClick={() => watch.step(-1)}
      >
        ‹ Back
      </Button>
      <Button disabled={past === undefined} onClick={() => watch.step(1)}>
        Forward ›
      </Button>
      <Button disabled={past === undefined} onClick={watch.live}>
        Now
      </Button>
      <span role="status" data-live={there && known && past === undefined}>
        {error ?? say}
      </span>
      {past !== undefined && <span className="cn-brain-kind">The game's picture stays where it paused.</span>}
    </div>
  );
}
