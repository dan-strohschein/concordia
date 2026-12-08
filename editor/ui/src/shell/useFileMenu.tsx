// The File menu (M18 18.30): Import… (Godot or Unreal, Unity later) and Export… (coming soon).
import { useMemo, useState } from "react";

import type { EditorSession } from "../engine/session";
import { ImportDialog } from "../import/ImportDialog";
import { systemSourcePicker } from "../import/sources";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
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
      <Dialog
        label="Export"
        onCancel={close}
        actions={
          <Button variant="primary" onClick={close}>
            OK
          </Button>
        }
      >
        <h2 className="cn-settings-heading">Export</h2>
        <p style={{ margin: 0 }}>Coming soon.</p>
      </Dialog>
    ) : null;
  return { menu, dialog };
}
