// The FileSystem dock (Godot's): the project's files as a `res://` tree from `project.files`.
// Double-clicking a scene opens it; clicking a material or a rig shows it in the Inspector; files that can be
// imported show an Import button; models can be dragged into the viewport. The listing refreshes
// when a scene is saved or opened and when an asset is written or imported.
import { isCodeFile } from "../code/languages";
import { useCallback, useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";
import { Icon, type IconName } from "../icons/Icon";
import type { KindName } from "../theme/tokens";
import { Button } from "../ui/Button";
import "../ui/styles";
import { isRigFile } from "../inspector/RigFileInspector";
import { importFile } from "./place";
import { baseName, buildTree, type FolderNode, type ProjectFile } from "./tree";

/** The drag-and-drop type carrying a `ProjectFile` as JSON. */
export const FILE_DRAG_TYPE = "application/x-concordia-file";

/** Each file kind's colour (`--k-*`). */
const KINDS: Record<ProjectFile["kind"], KindName> = {
  scene: "scene",
  prefab: "prefab",
  model: "model",
  image: "image",
  material: "material",
  lut: "lut",
  other: "file",
};

const ICONS: Record<ProjectFile["kind"], IconName> = {
  scene: "scene",
  prefab: "prefab",
  model: "entity",
  image: "image",
  material: "material",
  lut: "lut",
  other: "file",
};

/** Graphs are `.graph.ron` files (the engine lists them as other files). */
export const isGraph = (path: string) => path.endsWith(".graph.ron");

/** Files the Inspector shows: materials and rigs. */
const inspectable = (file: ProjectFile) => file.kind === "material" || isRigFile(file.path);

interface FileSystemProps {
  session: EditorSession;
  onOpenScene: (path: string) => void;
  /** Called when a `.graph.ron` is double-clicked (opened in the Graph panel). */
  onOpenGraph?: (path: string) => void;
  /** Called when another text file is double-clicked, or any with ⌥ (opened in a code tab). */
  onOpenCode?: (path: string) => void;
  /** Called when a material is double-clicked (opened in a material tab). */
  onOpenMaterial?: (path: string) => void;
  /** Called when a material or a rig is clicked (shown in the Inspector). */
  onSelectFile?: (path: string) => void;
  /** The file the Inspector shows, highlighted. */
  selected?: string | undefined;
}

export function FileSystem(props: FileSystemProps) {
  const { session, onOpenScene, onOpenGraph, onOpenCode, onOpenMaterial, onSelectFile, selected } = props;
  const [root, setRoot] = useState<FolderNode>();
  const [error, setError] = useState<string>();
  const refresh = useCallback(() => {
    session.call<{ files: ProjectFile[] }>("project.files").then(
      (r) => {
        setRoot(buildTree(r.files));
        setError(undefined);
      },
      (e: unknown) => setError(String(e)),
    );
  }, [session]);
  useEffect(() => {
    refresh();
    return session.onEvent((e) => {
      if (e.topic === "scene" || e.topic === "asset") refresh();
    });
  }, [session, refresh]);
  const onImport = (file: ProjectFile) =>
    void importFile(session, file.path).then(refresh, (e: unknown) => setError(String(e)));
  if (error !== undefined) return <p style={{ padding: 8, color: "var(--c-plasma)" }}>{error}</p>;
  if (root === undefined) return <p style={{ padding: 8, color: "var(--c-mute)" }}>Loading…</p>;
  return (
    <ul role="tree" aria-label="Project files" style={{ listStyle: "none", margin: 0, padding: "2px 4px" }}>
      <Folder
        node={root}
        depth={0}
        onOpenScene={onOpenScene}
        onOpenGraph={onOpenGraph}
        onOpenCode={onOpenCode}
        onOpenMaterial={onOpenMaterial}
        onImport={onImport}
        onSelectFile={onSelectFile ?? (() => undefined)}
        selected={selected}
      />
    </ul>
  );
}

interface RowProps {
  depth: number;
  onOpenScene: (path: string) => void;
  onOpenGraph: ((path: string) => void) | undefined;
  onOpenCode: ((path: string) => void) | undefined;
  onOpenMaterial: ((path: string) => void) | undefined;
  onImport: (file: ProjectFile) => void;
  onSelectFile: (path: string) => void;
  selected: string | undefined;
}

function Folder({ node, depth, ...rest }: RowProps & { node: FolderNode }) {
  const [open, setOpen] = useState(true);
  return (
    <li role="treeitem" aria-expanded={open}>
      <div className="cn-row" data-effect="lock" style={{ paddingLeft: depth * 12 }} onClick={() => setOpen(!open)}>
        <Icon name={open ? "caretDown" : "caretRight"} size={12} />
        <Icon name="folder" kind="folder" size={14} />
        <span className="cn-row-label">{node.name}</span>
      </div>
      {open && (
        <ul role="group" style={{ listStyle: "none", margin: 0, padding: 0 }}>
          {node.folders.map((f) => (
            <Folder key={f.path} node={f} depth={depth + 1} {...rest} />
          ))}
          {node.files.map((f) => (
            <File key={f.path} file={f} depth={depth + 1} {...rest} />
          ))}
        </ul>
      )}
    </li>
  );
}

function File({
  file,
  depth,
  onOpenScene,
  onOpenGraph,
  onOpenCode,
  onOpenMaterial,
  onImport,
  onSelectFile,
  selected,
}: RowProps & { file: ProjectFile }) {
  const code = isCodeFile(file.path);
  const name = baseName(file.path);
  const draggable = file.kind === "model";
  const isSelected = file.path === selected;
  return (
    <li role="treeitem" title={file.path} aria-label={name} aria-selected={isSelected}>
      <div
        draggable={draggable}
        onDragStart={(e) => {
          e.dataTransfer.setData(FILE_DRAG_TYPE, JSON.stringify(file));
          e.dataTransfer.effectAllowed = "copy";
        }}
        onClick={() => inspectable(file) && onSelectFile(file.path)}
        onDoubleClick={(e) => {
          if (e.altKey && code) onOpenCode?.(file.path);
          else if (file.kind === "scene") onOpenScene(file.path);
          else if (isGraph(file.path)) onOpenGraph?.(file.path);
          else if (file.kind === "material") onOpenMaterial?.(file.path);
          else if (code) onOpenCode?.(file.path);
        }}
        className="cn-row"
        data-effect="lock"
        data-selected={isSelected}
        style={{ paddingLeft: depth * 12 + 12 }}
      >
        <Icon
          name={isGraph(file.path) ? "graph" : file.kind === "other" && code ? "code" : ICONS[file.kind]}
          kind={isGraph(file.path) ? "graph" : KINDS[file.kind]}
          size={14}
        />
        <span className="cn-row-label">{name}</span>
        {file.importer !== null && file.asset === null && (
          <Button aria-label={`Import ${name}`} onClick={() => onImport(file)}>
            Import
          </Button>
        )}
      </div>
    </li>
  );
}
