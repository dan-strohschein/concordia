// The File menu (M18 18.30): Import… (Godot or Unreal, Unity later) and Export… (package the game).
import { useMemo, useState } from "react";

import type { EditorSession } from "../engine/session";
import { ExportDialog } from "../export/ExportDialog";
import { ImportDialog } from "../import/ImportDialog";
import { systemSourcePicker } from "../import/sources";
import type { Menu } from "./MenuBar";

/** The File menu and the dialog it has open. */
export function useFileMenu(session: EditorSession) {
  const [open, setOpen] = useState<"import" | "export">();
  const picker = useMemo(() => systemSourcePicker(), []);
  const close = () => setOpen(undefined);
  const menu: Menu = {
    label: "File",
    items: [
      { label: "Import…", run: () => setOpen("import") },
      { label: "Export…", run: () => setOpen("export") },
    ],
  };
  const dialog =
    open === "import" ? (
      <ImportDialog session={session} picker={picker} onClose={close} />
    ) : open === "export" ? (
      <ExportDialog session={session} onClose={close} />
    ) : null;
  return { menu, dialog };
}
