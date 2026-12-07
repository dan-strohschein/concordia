// The open code tabs' shared state (ADR-0384): which have unsaved changes, and each tab's Save,
// Undo and Redo, so the menus and the close guards can reach the tab that is showing.
import { useSyncExternalStore } from "react";

/** What a code tab offers the rest of the editor. */
export interface CodeActions {
  /** Saves; false when it didn't (refused, cancelled or failed). */
  save: () => Promise<boolean>;
  undo: () => void;
  redo: () => void;
  /** Closes the tab, asking first when it has unsaved changes. */
  close: () => void;
}

/** The open code tabs: unsaved paths and each tab's actions. */
export class CodeDocuments {
  private dirty: ReadonlySet<string> = new Set();
  private readonly actions = new Map<string, CodeActions>();
  private readonly listeners = new Set<() => void>();

  /** Marks `path` saved or not. */
  setDirty(path: string, dirty: boolean): void {
    if (this.dirty.has(path) === dirty) return;
    const next = new Set(this.dirty);
    if (dirty) next.add(path);
    else next.delete(path);
    this.dirty = next;
    this.listeners.forEach((l) => l());
  }

  /** The paths with unsaved changes (a new set after each change). */
  unsaved(): ReadonlySet<string> {
    return this.dirty;
  }

  /** A tab's actions while it is open; returns the function that removes them. */
  register(path: string, actions: CodeActions): () => void {
    this.actions.set(path, actions);
    return () => {
      if (this.actions.get(path) === actions) this.actions.delete(path);
      this.setDirty(path, false);
    };
  }

  /** The open tab's actions for `path`, if any. */
  actionsFor(path: string): CodeActions | undefined {
    return this.actions.get(path);
  }

  /** Saves every unsaved tab; false if any didn't save. */
  async saveAll(): Promise<boolean> {
    const results = await Promise.all([...this.dirty].map((p) => this.actions.get(p)?.save() ?? false));
    return results.every(Boolean);
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };
}

/** The unsaved code tabs' paths, re-rendering when they change. */
export function useUnsaved(docs: CodeDocuments): ReadonlySet<string> {
  return useSyncExternalStore(docs.subscribe, () => docs.unsaved());
}
