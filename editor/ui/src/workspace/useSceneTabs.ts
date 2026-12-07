// The workspace's tabs, kept in step with the engine's open scene: its `scene` events add, show
// and rename scene tabs, whoever opened the scene (a menu, the FileSystem dock or an agent).
import { useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";
import { INITIAL, sceneSaved, sceneShown, type Workspace } from "./tabs";

type SetWorkspace = React.Dispatch<React.SetStateAction<Workspace>>;

export function useSceneTabs(session: EditorSession): [Workspace, SetWorkspace] {
  const [workspace, setWorkspace] = useState(INITIAL);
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
      if (e["event"] === "saved") setWorkspace((w) => sceneSaved(w, path));
      else setWorkspace((w) => sceneShown(w, path));
    });
    return () => {
      live = false;
      stop();
    };
  }, [session]);
  return [workspace, setWorkspace];
}
