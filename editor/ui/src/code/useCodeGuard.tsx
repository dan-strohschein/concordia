// Before the window, the project or the editor closes, unsaved code tabs are saved or let go.
import { useCallback, useState } from "react";

import { UnsavedDialog } from "../files/dialogs";
import type { UnsavedChoice } from "../files/scenes";
import type { CodeDocuments } from "./documents";

/** What closing asks of the code tabs: may it go ahead, is anything unsaved, and its dialog. */
export interface CodeGuard {
  mayClose: () => Promise<boolean>;
  dirty: () => boolean;
  dialog: React.ReactNode;
}

/** The label for unsaved `paths`: one file's name, or how many files. */
export function unsavedLabel(paths: ReadonlySet<string>): string {
  const [only] = paths;
  if (paths.size === 1 && only !== undefined) return only.split("/").pop() ?? only;
  return `${paths.size} files`;
}

export function useCodeGuard(docs: CodeDocuments): CodeGuard {
  const [pending, setPending] = useState<{ label: string; resolve: (c: UnsavedChoice) => void }>();
  const mayClose = useCallback(async () => {
    const unsaved = docs.unsaved();
    if (unsaved.size === 0) return true;
    const choice = await new Promise<UnsavedChoice>((resolve) => setPending({ label: unsavedLabel(unsaved), resolve }));
    if (choice === "cancel") return false;
    return choice === "discard" || (await docs.saveAll());
  }, [docs]);
  const dirty = useCallback(() => docs.unsaved().size > 0, [docs]);
  const dialog = pending && (
    <UnsavedDialog
      scene={pending.label}
      onChoose={(choice) => {
        setPending(undefined);
        pending.resolve(choice);
      }}
    />
  );
  return { mayClose, dirty, dialog };
}
