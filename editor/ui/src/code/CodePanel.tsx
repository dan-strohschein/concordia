// A code tab (ADR-0384): one project text file in CodeMirror, with its own undo history. Save goes
// through the engine's `file.write`, which refuses when the file changed on disk since it was read.
import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab, redo, undo } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap, indentOnInput } from "@codemirror/language";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import { Compartment, EditorState, type Text } from "@codemirror/state";
import {
  crosshairCursor,
  drawSelection,
  dropCursor,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  rectangularSelection,
} from "@codemirror/view";
import { useEffect, useRef, useState } from "react";

import type { EditorSession } from "../engine/session";
import { Button } from "../ui/Button";
import type { CodeDocuments } from "./documents";
import { readFile, writeFile } from "./files";
import { languageOf } from "./languages";
import { codeTheme } from "./theme";

interface Props {
  session: EditorSession;
  path: string;
  docs: CodeDocuments;
  /** The tab is showing (it takes the keyboard when it starts showing). */
  shown: boolean;
  /** ⌘W in the tab: close it (the workspace asks about unsaved changes). */
  onRequestClose: () => void;
}

type Status = { state: "loading" } | { state: "ready" } | { state: "failed"; error: string };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function CodePanel({ session, path, docs, shown, onRequestClose }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView>(undefined);
  const disk = useRef<{ version: string; text: Text }>(undefined);
  const [status, setStatus] = useState<Status>({ state: "loading" });
  const [conflict, setConflict] = useState(false);
  const [problem, setProblem] = useState<string>();
  const [cursor, setCursor] = useState({ line: 1, col: 1 });
  const reload = useRef<() => Promise<void>>(async () => undefined);
  const overwrite = useRef<() => Promise<boolean>>(async () => false);
  const close = useRef(onRequestClose);
  useEffect(() => {
    close.current = onRequestClose;
  });
  const language = languageOf(path);

  useEffect(() => {
    let live = true;
    const languageSlot = new Compartment();
    const markDirty = (doc: Text) => docs.setDirty(path, disk.current !== undefined && !doc.eq(disk.current.text));

    const save = async (force = false): Promise<boolean> => {
      const v = view.current;
      if (v === undefined) return false;
      const doc = v.state.doc;
      try {
        const r = await writeFile(session, path, doc.toString(), disk.current?.version, force);
        if (!r.saved) {
          setConflict(true);
          return false;
        }
        disk.current = { version: r.version, text: doc };
        setConflict(false);
        setProblem(undefined);
        markDirty(v.state.doc);
        return true;
      } catch (e) {
        setProblem(`Couldn't save: ${message(e)}`);
        return false;
      }
    };

    readFile(session, path)
      .then(async (file) => {
        if (!live || host.current === null) return;
        const state = EditorState.create({
          doc: file.text,
          extensions: [
            lineNumbers(),
            highlightActiveLineGutter(),
            highlightSpecialChars(),
            history(),
            foldGutter(),
            drawSelection(),
            dropCursor(),
            EditorState.allowMultipleSelections.of(true),
            indentOnInput(),
            bracketMatching(),
            closeBrackets(),
            rectangularSelection(),
            crosshairCursor(),
            highlightActiveLine(),
            highlightSelectionMatches(),
            keymap.of([
              { key: "Mod-s", preventDefault: true, run: () => (void save(), true) },
              { key: "Mod-w", preventDefault: true, run: () => (close.current(), true) },
              ...closeBracketsKeymap,
              ...defaultKeymap,
              ...searchKeymap,
              ...historyKeymap,
              ...foldKeymap,
              indentWithTab,
            ]),
            languageSlot.of([]),
            codeTheme,
            EditorView.updateListener.of((u) => {
              if (u.docChanged) markDirty(u.state.doc);
              if (u.selectionSet || u.docChanged) {
                const head = u.state.selection.main.head;
                const line = u.state.doc.lineAt(head);
                setCursor({ line: line.number, col: head - line.from + 1 });
              }
            }),
          ],
        });
        disk.current = { version: file.version, text: state.doc };
        view.current = new EditorView({ state, parent: host.current });
        setStatus({ state: "ready" });
        const highlighting = await language.load?.();
        if (live && highlighting !== undefined)
          view.current.dispatch({ effects: languageSlot.reconfigure(highlighting) });
      })
      .catch((e: unknown) => live && setStatus({ state: "failed", error: message(e) }));

    const unregister = docs.register(path, {
      save: () => save(),
      undo: () => void (view.current && undo(view.current)),
      redo: () => void (view.current && redo(view.current)),
      close: () => close.current(),
    });
    reload.current = async () => {
      const v = view.current;
      if (v === undefined) return;
      const file = await readFile(session, path);
      v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: file.text } });
      disk.current = { version: file.version, text: v.state.doc };
      setConflict(false);
      markDirty(v.state.doc);
    };
    overwrite.current = () => save(true);
    return () => {
      live = false;
      unregister();
      view.current?.destroy();
      view.current = undefined;
    };
    // `language` follows `path`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session, path, docs]);

  useEffect(() => {
    if (shown && status.state === "ready") view.current?.focus();
  }, [shown, status.state]);

  return (
    <div style={{ display: "flex", flexDirection: "column", height: "100%", minHeight: 0, minWidth: 0 }}>
      {conflict && (
        <div role="alert" className="cn-code-banner">
          <span>This file changed on disk since you opened it. Saving would overwrite that change.</span>
          <Button onClick={() => void reload.current()}>Reload (lose my changes)</Button>
          <Button variant="danger" onClick={() => void overwrite.current()}>
            Overwrite
          </Button>
        </div>
      )}
      {problem !== undefined && (
        <div role="alert" className="cn-code-banner" data-tone="fault">
          {problem}
        </div>
      )}
      {status.state === "failed" && (
        <p role="alert" style={{ padding: "var(--space-3)", color: "var(--c-plasma)" }}>
          Couldn&apos;t open {path}: {status.error}
        </p>
      )}
      {status.state === "loading" && <p style={{ padding: "var(--space-3)", color: "var(--c-haze)" }}>Opening…</p>}
      <div ref={host} aria-label={`Code: ${path}`} style={{ flex: 1, minHeight: 0, overflow: "hidden" }} />
      <div className="cn-code-status" aria-label="Code status">
        <span>{path}</span>
        <span style={{ marginLeft: "auto" }}>
          Ln {cursor.line}, Col {cursor.col}
        </span>
        <span>{language.name}</span>
      </div>
    </div>
  );
}
