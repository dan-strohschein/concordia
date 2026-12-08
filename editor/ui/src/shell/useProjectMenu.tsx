// The Project menu (ADR-0382; M18 18.13): Open Project…, recent projects and Close Project. Each
// asks about unsaved changes, then shows the loading dialog while the editor relaunches.
import { useEffect, useMemo, useState } from "react";

import type { EditorSession } from "../engine/session";
import { type KeyValueStore, RecentProjects } from "../files/recent";
import { LoadingScreen } from "./Loading";
import type { Menu } from "./MenuBar";
import { projectName, type ProjectShell } from "./projectShell";

interface Switching {
  project: string;
  action: string;
}

/**
 * The Project menu and its loading dialog. `mayClose` guards unsaved changes; `shell` is the
 * desktop shell (none in a browser, where the items are disabled).
 */
export function useProjectMenu(
  session: EditorSession,
  mayClose: () => Promise<boolean>,
  shell: ProjectShell | undefined,
  store: KeyValueStore | undefined,
) {
  const recent = useMemo(() => new RecentProjects(store), [store]);
  const [root, setRoot] = useState<string>();
  const [switching, setSwitching] = useState<Switching>();
  const [error, setError] = useState<string>();
  useEffect(() => {
    let live = true;
    session
      .call<{ name?: unknown; root?: unknown }>("project.info")
      .then((info) => {
        if (!live || typeof info.root !== "string") return;
        recent.add(info.root);
        setRoot(info.root);
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [session, recent]);

  const switchTo = async (project: string | undefined) => {
    if (shell === undefined || !(await mayClose())) return;
    setError(undefined);
    setSwitching(
      project === undefined
        ? { project: root === undefined ? "" : projectName(root), action: "Closing" }
        : { project: projectName(project), action: "Opening" },
    );
    try {
      await shell.switchTo(project);
    } catch (e: unknown) {
      setSwitching(undefined);
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  const run = (work: () => Promise<unknown>) => () =>
    void work().catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  const enabled = shell !== undefined;
  const others = recent.list().filter((p) => p !== root);
  const menu: Menu = {
    label: "Project",
    items: [
      {
        label: "Open Project…",
        enabled,
        run: run(async () => {
          const picked = await shell?.pick();
          if (picked !== undefined) await switchTo(picked);
        }),
      },
      "separator",
      ...(others.length === 0
        ? [{ label: "No Recent Projects", enabled: false, run: () => undefined }]
        : others.map((path) => ({
            label: `Open Recent: ${projectName(path)}`,
            enabled,
            run: run(() => switchTo(path)),
          }))),
      "separator",
      { label: "Close Project", enabled, run: run(() => switchTo(undefined)) },
    ],
  };
  const overlay =
    switching === undefined ? null : <LoadingScreen project={switching.project} action={switching.action} overlay />;
  return { menu, overlay, error };
}
