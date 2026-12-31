// File ▸ New Behavior…, New Profile… and New Position Query… (M23b 23b.2, 23b.5): each asks for a
// path, makes a small working file there and opens it.
import { useState } from "react";

import { writeFile } from "../code/files";
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { PathDialog } from "../files/dialogs";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import type { MenuItem } from "../ui/Menu";
import type { WorkspaceTab } from "../workspace/tabs";
import { mayBeBrain } from "./files";

interface NewFile {
  title: string;
  initial: string;
  extension: string;
  tab: "behavior" | "profile" | "query";
  /** Writes the file; `brain` is the brain whose tab shows, if one does. */
  make: (session: EditorSession, path: string, brain: string) => Promise<void>;
}

const taken = (path: string) => new Error(`${path} already exists. Pick another name.`);

/** Makes an empty brain at `path`; a file already there is refused. */
export async function makeBrain(session: EditorSession, path: string): Promise<void> {
  const { files } = await session.call<{ files: { path: string }[] }>("project.files");
  if (files.some((f) => f.path === path)) throw taken(path);
  const edits = [{ AddNode: { id: null, op: "behavior.root", at: null } }];
  await session.call("graph.apply", { path, kind: "Behavior", edits, actor: EDITOR_ACTOR });
}

/** Writes `text` to a new file at `path`; a file already there is refused. */
async function makeText(session: EditorSession, path: string, text: string): Promise<void> {
  const { saved } = await writeFile(session, path, text, undefined);
  if (!saved) throw taken(path);
}

/** Makes a profile at `path` that uses `brain` and the engine's defaults. */
export const makeProfile = (session: EditorSession, path: string, brain: string): Promise<void> =>
  makeText(session, path, `Profile(\n    format: 1,\n    brain: ${JSON.stringify(brain)},\n)\n`);

/** Makes a position query at `path`: points around the actor, the nearest to walk to first. */
export const makeQuery = (session: EditorSession, path: string): Promise<void> =>
  makeText(
    session,
    path,
    `PositionQuery(
    generator: Ring(around: Me, radii: [4.0, 8.0], count: 12),
    filters: [Reachable],
    scores: [(measure: PathLength, range: (30.0, 0.0))],
)
`,
  );

const KINDS: readonly NewFile[] = [
  { title: "New Behavior", initial: "ai/new.graph.ron", extension: ".graph.ron", tab: "behavior", make: makeBrain },
  { title: "New Profile", initial: "ai/new.profile.ron", extension: ".profile.ron", tab: "profile", make: makeProfile },
  { title: "New Position Query", initial: "ai/new.query.ron", extension: ".query.ron", tab: "query", make: makeQuery },
];

/** The brain a tab shows (`behavior:<path>`), or nothing. */
const brainOf = (tabId: string): string => {
  const path = tabId.startsWith("behavior:") ? tabId.slice("behavior:".length) : "";
  return mayBeBrain(path) ? path : "";
};

/** The File menu's entries and their dialogs. `active` is the id of the tab that shows. */
export function useNewAiFile(session: EditorSession, active: string, open: (tab: WorkspaceTab) => void) {
  const [asking, setAsking] = useState<NewFile>();
  const [failed, setFailed] = useState<{ title: string; why: string }>();
  const items = KINDS.map((kind): MenuItem => ({ label: `${kind.title}…`, run: () => setAsking(kind) }));
  const create = (kind: NewFile, path: string) => {
    setAsking(undefined);
    kind.make(session, path, brainOf(active)).then(
      () => open({ kind: kind.tab, path }),
      (e: unknown) => setFailed({ title: kind.title, why: e instanceof Error ? e.message : String(e) }),
    );
  };
  const dialog = (
    <>
      {asking && (
        <PathDialog
          prompt={{ ...asking, confirm: "Create" }}
          onSubmit={(path) => create(asking, path)}
          onCancel={() => setAsking(undefined)}
        />
      )}
      {failed && (
        <Dialog
          label={failed.title}
          onCancel={() => setFailed(undefined)}
          actions={
            <Button autoFocus onClick={() => setFailed(undefined)}>
              OK
            </Button>
          }
        >
          <p style={{ margin: 0 }}>{failed.why}</p>
        </Dialog>
      )}
    </>
  );
  return { items, dialog };
}
