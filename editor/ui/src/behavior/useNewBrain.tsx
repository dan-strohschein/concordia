// File ▸ New Behavior… (M23b 23b.2): asks for a path, makes an empty brain there and opens it.
import { useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { PathDialog } from "../files/dialogs";
import { Dialog } from "../ui/Dialog";
import { Button } from "../ui/Button";
import type { MenuItem } from "../ui/Menu";
import type { WorkspaceTab } from "../workspace/tabs";

const PROMPT = { title: "New Behavior", initial: "ai/new.graph.ron", confirm: "Create", extension: ".graph.ron" };

/** Makes an empty brain at `path`; a file already there is refused. */
export async function makeBrain(session: EditorSession, path: string): Promise<void> {
  const { files } = await session.call<{ files: { path: string }[] }>("project.files");
  if (files.some((f) => f.path === path)) throw new Error(`${path} already exists. Pick another name.`);
  const edits = [{ AddNode: { id: null, op: "behavior.root", at: null } }];
  await session.call("graph.apply", { path, kind: "Behavior", edits, actor: EDITOR_ACTOR });
}

export function useNewBrain(session: EditorSession, open: (tab: WorkspaceTab) => void) {
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState<string>();
  const item: MenuItem = { label: "New Behavior…", run: () => setAsking(true) };
  const create = (path: string) => {
    setAsking(false);
    makeBrain(session, path).then(
      () => open({ kind: "behavior", path }),
      (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
    );
  };
  const dialog = (
    <>
      {asking && <PathDialog prompt={PROMPT} onSubmit={create} onCancel={() => setAsking(false)} />}
      {error !== undefined && (
        <Dialog
          label="New Behavior"
          onCancel={() => setError(undefined)}
          actions={
            <Button autoFocus onClick={() => setError(undefined)}>
              OK
            </Button>
          }
        >
          <p style={{ margin: 0 }}>{error}</p>
        </Dialog>
      )}
    </>
  );
  return { item, dialog };
}
