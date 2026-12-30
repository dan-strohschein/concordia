// The names of the things an actor knows (M23b 23b.4), each looked up once.
import { useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";
import type { Actor } from "./useActors";
import type { Known } from "./watch";

const entityIn = (value: Known) =>
  typeof value === "object" && typeof value["Entity"] === "string" ? value["Entity"] : undefined;

/** Names by id: the `actors`' own, and those of everything else in `knows`. */
export function useNames(
  session: EditorSession,
  actors: readonly Actor[],
  knows: Record<string, Known> | undefined,
): Record<string, string> {
  const [found, setFound] = useState<Record<string, string>>({});
  const names = { ...found, ...Object.fromEntries(actors.map((a) => [a.id, a.name])) };
  const missing = Object.values(knows ?? {})
    .map(entityIn)
    .find((id) => id !== undefined && names[id] === undefined);
  useEffect(() => {
    if (missing === undefined) return;
    const note = (name: string) => setFound((now) => ({ ...now, [missing]: name }));
    session.call<{ components: { Name?: string } }>("entity.get", { id: missing, world: "play" }).then(
      (e) => note(e.components.Name ?? "someone"),
      () => note("someone gone"),
    );
  }, [session, missing]);
  return names;
}
