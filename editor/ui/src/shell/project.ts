// The open project's name (ADR-0382), for the Scene dock's title.
import { useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";

/** The Scene dock's title: "Scene :: <project>", or "Scene" until the name is known. */
export const sceneDockTitle = (project: string | undefined): string =>
  project === undefined ? "Scene" : `Scene :: ${project}`;

/** The open project's name from `project.info`, once known. */
export function useProjectName(session: EditorSession): string | undefined {
  const [name, setName] = useState<string>();
  useEffect(() => {
    let live = true;
    session
      .call<{ name?: unknown }>("project.info")
      .then((info) => {
        if (live && typeof info.name === "string" && info.name !== "") setName(info.name);
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [session]);
  return name;
}
