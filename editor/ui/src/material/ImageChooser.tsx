// Choosing an image for a texture slot (ADR-0385): the system file picker in the desktop shell,
// or a list of the project's images in a browser. The answer is an `asset:<id>` reference,
// importing the image first when it hasn't been.
import { createContext, useContext, useState } from "react";

import type { EditorSession } from "../engine/session";
import { systemImagePicker, type FilePicker } from "../files/browse";
import { importFile } from "../files/place";
import type { ProjectFile } from "../files/tree";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";

/** Asks for an image; resolves to its `asset:<id>` reference, or undefined if cancelled. */
export type ChooseImage = () => Promise<string | undefined>;

const ChooseImageContext = createContext<ChooseImage | undefined>(undefined);

/** The chooser for texture slots below; undefined outside a material editor. */
export const useChooseImage = () => useContext(ChooseImageContext);

/** The `asset:<id>` reference of project image `path`, importing it when needed. */
async function referenceOf(session: EditorSession, path: string): Promise<string> {
  const { files } = await session.call<{ files: ProjectFile[] }>("project.files");
  const known = files.find((f) => f.path === path)?.asset;
  return `asset:${known ?? (await importFile(session, path))}`;
}

interface Asking {
  images: ProjectFile[];
  answer: (path: string | undefined) => void;
}

export function ImageChooserProvider({
  session,
  children,
  picker = systemImagePicker(),
}: {
  session: EditorSession;
  children: React.ReactNode;
  /** The system picker; without one, a list of the project's images. */
  picker?: FilePicker | undefined;
}) {
  const [asking, setAsking] = useState<Asking>();
  const pick = async (): Promise<string | undefined> => {
    if (picker !== undefined) return picker();
    const { files } = await session.call<{ files: ProjectFile[] }>("project.files");
    return new Promise((answer) => setAsking({ images: files.filter((f) => f.kind === "image"), answer }));
  };
  const choose: ChooseImage = async () => {
    const path = await pick();
    return path === undefined ? undefined : referenceOf(session, path);
  };
  const close = (path: string | undefined) => {
    asking?.answer(path);
    setAsking(undefined);
  };
  return (
    <ChooseImageContext.Provider value={choose}>
      {children}
      {asking !== undefined && (
        <Dialog
          label="Choose Image"
          onCancel={() => close(undefined)}
          actions={<Button onClick={() => close(undefined)}>Cancel</Button>}
        >
          <strong style={{ font: "600 var(--size-md) var(--font-display)" }}>Choose Image</strong>
          {asking.images.length === 0 ? (
            <p className="cn-mat-note">The project has no images yet.</p>
          ) : (
            <ul role="listbox" aria-label="Project images" className="cn-mat-images">
              {asking.images.map((f) => (
                <li
                  key={f.path}
                  role="option"
                  aria-selected={false}
                  tabIndex={0}
                  onClick={() => close(f.path)}
                  onKeyDown={(e) => e.key === "Enter" && close(f.path)}
                >
                  {f.path}
                </li>
              ))}
            </ul>
          )}
        </Dialog>
      )}
    </ChooseImageContext.Provider>
  );
}
