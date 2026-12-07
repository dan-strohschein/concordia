// The Scene dock (Godot) / Outliner: the entity tree; click selects, F2 renames, Delete removes the
// subtree, ⌘D duplicates, right-click adds templates (EntityMenu).
// Edits patch only the entities they touched, and only the rows in view are rendered.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { TimeoutError } from "../api/client";
import type { EditorSession } from "../engine/session";
import { Icon } from "../icons/Icon";
import "../ui/styles";
import { agentEntities } from "../workspace/presence";
import { useFading } from "../workspace/useFading";
import { deleteEntity, duplicateEntity } from "./actions";
import { EntityMenu, type MenuTarget } from "./EntityMenu";
import { flatten, rowWindow, scrollToShow, type FlatRow } from "./rows";
import { OutlinerTree, type TreeNode } from "./tree";

interface Props {
  session: EditorSession;
  selected: string | undefined;
  onSelect: (id: string | undefined) => void;
}

const ROW_HEIGHT = 20;
const OVERSCAN = 10;
/** Edits touching more entities than this refresh the whole list instead. */
const PATCH_LIMIT = 200;
/** Times a refresh that timed out is asked again, and the pause between. */
const REFRESH_RETRIES = 5;
const RETRY_MS = 250;
const delay = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** The scene's entity tree, patched from edit events and rebuilt on scene changes (in order). */
function useEntityTree(session: EditorSession): TreeNode[] {
  const tree = useRef(new OutlinerTree([]));
  const [roots, setRoots] = useState<TreeNode[]>([]);
  const queue = useRef(Promise.resolve());
  const enqueue = useCallback((work: () => Promise<void>) => {
    queue.current = queue.current.then(work, work);
  }, []);
  // The tree patches in place; a fresh (shallow) roots array tells React it changed.
  const bump = useCallback(() => setRoots([...tree.current.roots()]), []);
  const refresh = useCallback(() => {
    // A call that timed out queued behind a busy engine: ask again rather than show an empty tree.
    const load = (attempt: number): Promise<void> =>
      session.entities().then(
        (all) => {
          tree.current = new OutlinerTree(all);
          bump();
        },
        (e: unknown) => {
          if (e instanceof TimeoutError && attempt < REFRESH_RETRIES)
            return delay(RETRY_MS).then(() => load(attempt + 1));
          tree.current = new OutlinerTree([]);
          bump();
        },
      );
    enqueue(() => load(0));
  }, [session, enqueue, bump]);
  useEffect(refresh, [refresh]);
  useEffect(
    () =>
      session.onEvent((e) => {
        if (e.topic === "scene") return refresh();
        if (e.topic !== "edit") return;
        const ids = e["entities"];
        if (!Array.isArray(ids) || ids.length > PATCH_LIMIT) return refresh();
        const changed = ids.filter((id): id is string => typeof id === "string");
        enqueue(() =>
          session.entityRows(changed).then((updates) => {
            tree.current.apply(updates);
            bump();
          }),
        );
      }),
    [session, refresh, enqueue, bump],
  );
  return roots;
}

/** Scrolls `element` to `top` (a DOM write, as effects may do). */
function scrollTop(element: HTMLElement, top: number) {
  element.scrollTop = top;
}

/** The list's scroll position and height, for rendering only the rows in view. */
function useScrollWindow(count: number) {
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ scrollTop: 0, height: 800 });
  useEffect(() => {
    const element = box.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => setView((v) => ({ ...v, height: element.clientHeight || v.height })));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  const onScroll = (e: React.UIEvent<HTMLDivElement>) => {
    const scrollTop = e.currentTarget.scrollTop;
    setView((v) => ({ ...v, scrollTop }));
  };
  const range = rowWindow({ count, ...view, rowHeight: ROW_HEIGHT, overscan: OVERSCAN });
  return { box, onScroll, range };
}

/** Entities an agent edited in the last few seconds (they show the agent dot). */
function useAgentTouched(session: EditorSession): ReadonlySet<string> {
  const { ids, mark } = useFading();
  useEffect(
    () =>
      session.onEvent((e) => {
        const touched = agentEntities(e);
        if (touched.length > 0) mark(...touched);
      }),
    [session, mark],
  );
  return ids;
}

export function Outliner({ session, selected, onSelect }: Props) {
  const roots = useEntityTree(session);
  const flat = useMemo(() => flatten(roots), [roots]);
  const { box, onScroll, range } = useScrollWindow(flat.length);
  // Like Godot's Scene dock: a new selection (from the viewport, an agent, a new entity) is scrolled into view.
  useEffect(() => {
    const element = box.current;
    if (!element || selected === undefined) return;
    const index = flat.findIndex((r) => r.node.id === selected);
    const height = element.clientHeight;
    const top = scrollToShow({ index, scrollTop: element.scrollTop, height, rowHeight: ROW_HEIGHT });
    if (top !== undefined) scrollTop(element, top);
  }, [box, flat, selected]);
  const [renaming, setRenaming] = useState<string>();
  const touched = useAgentTouched(session);
  const [menu, setMenu] = useState<MenuTarget>();
  const select = (work: Promise<string | undefined>) => void work.then(onSelect, (e: unknown) => console.warn(e));

  const rename = (id: string, name: string) => {
    setRenaming(undefined);
    if (name.trim() !== "") void session.setComponent(id, "Name", name.trim());
  };
  const onKey = (e: React.KeyboardEvent) => {
    if (selected === undefined) return;
    if (e.key === "F2") setRenaming(selected);
    if (e.key === "Delete" || e.key === "Backspace") select(deleteEntity(session, selected));
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "d") {
      e.preventDefault();
      select(duplicateEntity(session, selected));
    }
  };
  const item = ({ node, depth }: FlatRow) => (
    <li key={node.id} role="treeitem" aria-level={depth + 1} aria-selected={node.id === selected}>
      <div
        onClick={() => onSelect(node.id)}
        onDoubleClick={() => setRenaming(node.id)}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
          onSelect(node.id);
          setMenu({ id: node.id, x: e.clientX, y: e.clientY });
        }}
        className="cn-row"
        data-effect="lock"
        data-selected={node.id === selected}
        style={{ height: ROW_HEIGHT, paddingLeft: 6 + depth * 14 }}
      >
        <Icon name="entity" kind="model" size={14} agent={touched.has(node.id)} />
        {renaming === node.id ? (
          <input
            autoFocus
            aria-label="Rename"
            defaultValue={node.label}
            onBlur={(e) => rename(node.id, e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") rename(node.id, e.currentTarget.value);
              if (e.key === "Escape") setRenaming(undefined);
            }}
          />
        ) : (
          <span className="cn-row-label">{node.label}</span>
        )}
        {touched.has(node.id) && <span data-presence="" aria-hidden title="An agent edited this recently" />}
      </div>
    </li>
  );
  return (
    <div
      ref={box}
      onScroll={onScroll}
      data-testid="outliner-scroll"
      style={{ flex: 1, minHeight: 0, overflowY: "auto" }}
      onContextMenu={(e) => {
        e.preventDefault();
        setMenu({ x: e.clientX, y: e.clientY });
      }}
    >
      <ul
        role="tree"
        aria-label="Scene"
        tabIndex={0}
        onKeyDown={onKey}
        style={{
          listStyle: "none",
          margin: 0,
          outline: "none",
          paddingTop: range.start * ROW_HEIGHT,
          paddingBottom: (flat.length - range.end) * ROW_HEIGHT,
          paddingLeft: 0,
          paddingRight: 0,
        }}
      >
        {flat.slice(range.start, range.end).map(item)}
      </ul>
      {menu && (
        <EntityMenu
          session={session}
          target={menu}
          onClose={() => setMenu(undefined)}
          onSelect={onSelect}
          onRename={setRenaming}
        />
      )}
    </div>
  );
}
