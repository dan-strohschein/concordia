// Modal dialogs for scene files: a path prompt (New Scene, Open, Save As) and Godot's
// "Save changes before closing?" prompt. Escape cancels both.
import { useState } from "react";

import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";

import type { ScenePicker } from "./browse";
import type { UnsavedChoice } from "./scenes";

export function UnsavedDialog({ scene, onChoose }: { scene: string; onChoose: (choice: UnsavedChoice) => void }) {
  return (
    <Dialog
      label="Unsaved changes"
      onCancel={() => onChoose("cancel")}
      actions={
        <>
          <Button onClick={() => onChoose("cancel")}>Cancel</Button>
          <Button variant="danger" onClick={() => onChoose("discard")}>
            Don&apos;t Save
          </Button>
          <Button variant="primary" autoFocus onClick={() => onChoose("save")}>
            Save
          </Button>
        </>
      }
    >
      <p style={{ margin: 0 }}>Save changes to &apos;{scene}&apos; before closing?</p>
    </Dialog>
  );
}

/** What a path prompt asks for. */
export interface PathPrompt {
  title: string;
  /** Pre-filled project-relative path. */
  initial: string;
  /** Paths offered in a list (e.g. existing scenes for Open). */
  suggestions?: string[];
  confirm: string;
  /** What the path ends in (default `.scene.ron`). */
  extension?: string;
  /** The system file picker, offered as "Browse…" when there is one. */
  browse?: ScenePicker;
}

export function PathDialog({
  prompt,
  onSubmit,
  onCancel,
}: {
  prompt: PathPrompt;
  onSubmit: (path: string) => void;
  onCancel: () => void;
}) {
  const [path, setPath] = useState(prompt.initial);
  const [refused, setRefused] = useState<string>();
  const { browse, extension = ".scene.ron" } = prompt;
  const pick = (picker: ScenePicker) => {
    setRefused(undefined);
    picker()
      .then((picked) => picked !== undefined && onSubmit(picked))
      .catch((e: unknown) => setRefused(e instanceof Error ? e.message : String(e)));
  };
  const valid = path.trim().endsWith(extension) && !path.startsWith("/") && !path.split("/").includes("..");
  return (
    <Dialog
      label={prompt.title}
      onCancel={onCancel}
      onSubmit={() => valid && onSubmit(path.trim())}
      actions={
        <>
          <Button onClick={onCancel}>Cancel</Button>
          <Button variant="primary" type="submit" disabled={!valid}>
            {prompt.confirm}
          </Button>
        </>
      }
    >
      <strong style={{ font: "600 var(--size-md) var(--font-display)" }}>{prompt.title}</strong>
      <label style={{ display: "flex", flexDirection: "column", gap: 4, color: "var(--c-haze)" }}>
        Path (res://)
        <span style={{ display: "flex", gap: "var(--space-2)" }}>
          <input
            className="cn-field"
            autoFocus
            style={{ flex: 1 }}
            value={path}
            onChange={(e) => setPath(e.target.value)}
            aria-invalid={!valid}
          />
          {browse !== undefined && <Button onClick={() => pick(browse)}>Browse…</Button>}
        </span>
      </label>
      {refused !== undefined && (
        <small role="alert" style={{ color: "var(--c-plasma)" }}>
          {refused}
        </small>
      )}
      {!valid && <small style={{ color: "var(--c-plasma)" }}>A project-relative path ending in {extension}</small>}
      {prompt.suggestions !== undefined && prompt.suggestions.length > 0 && (
        <ul aria-label="Scenes" style={{ listStyle: "none", margin: 0, padding: 0, maxHeight: 200, overflow: "auto" }}>
          {prompt.suggestions.map((s) => (
            <li key={s}>
              <button
                type="button"
                className="cn-menu-item cn-focusable"
                aria-current={s === path}
                style={{
                  background: s === path ? "color-mix(in srgb, var(--c-ion) 14%, transparent)" : undefined,
                  fontFamily: "var(--font-mono)",
                }}
                onClick={() => setPath(s)}
                onDoubleClick={() => onSubmit(s)}
              >
                {s}
              </button>
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}
