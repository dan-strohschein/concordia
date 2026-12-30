// From an actor picked in the game to its brain (M23b 23b.4).
import { Button } from "../ui/Button";
import type { Thinker } from "./useActorOf";

/** Opens the picked actor's brain, where it is watched. */
export function WatchLink({ actor, onOpenBrain }: { actor: Thinker; onOpenBrain: (path: string) => void }) {
  return (
    <p className="cn-watch-link">
      <Button variant="primary" onClick={() => onOpenBrain(actor.tree)}>
        Watch {actor.name} think
      </Button>
    </p>
  );
}
