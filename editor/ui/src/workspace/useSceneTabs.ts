// The workspace's tabs, kept in step with the engine's open scene: its `scene` events add, show,
// rename and close scene tabs, whoever caused them (a menu, the FileSystem dock or an agent).
import { useEffect, useRef, useState } from "react";

import type { EditorSession } from "../engine/session";
import { INITIAL, neighbourScene, sceneClosed, sceneSaved, sceneShown, type Workspace } from "./tabs";

type SetWorkspace = React.Dispatch<React.SetStateAction<Workspace>>;

/** The workspace and its setter; `reopen` opens the neighbour of a scene that closed (ADR-0382). */
export function useSceneTabs(session: EditorSession, reopen?: (path: string) => void): [Workspace, SetWorkspace] {
  const [workspace, setWorkspace] = useState(INITIAL);
  const latest = useRef({ workspace, reopen });
  useEffect(() => {
    latest.current = { workspace, reopen };
  });
  useEffect(() => {
    let live = true;
    session
      .call<{ path?: unknown }>("scene.info")
      .then((info) => {
        const path = info.path;
        if (live && typeof path === "string") setWorkspace((w) => (w.scene === undefined ? sceneShown(w, path) : w));
      })
      .catch(() => undefined);
    const stop = session.onEvent((e) => {
      const path = e["path"];
      if (e.topic !== "scene" || typeof path !== "string") return;
      if (e["event"] === "saved") return setWorkspace((w) => sceneSaved(w, path));
      if (e["event"] !== "closed") return setWorkspace((w) => sceneShown(w, path));
      const next = neighbourScene(latest.current.workspace, `scene:${path}`);
      setWorkspace((w) => sceneClosed(w, path));
      if (next !== undefined) latest.current.reopen?.(next);
    });
    return () => {
      live = false;
      stop();
    };
  }, [session]);
  return [workspace, setWorkspace];
}
