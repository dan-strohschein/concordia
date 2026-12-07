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
import { codeExtensions, type CodeSettings } from "./codeSettings";
import type { CodeDocuments } from "./documents";
import { type FileText, readFile, writeFile } from "./files";
import { languageOf } from "./languages";
import { onDiskChange } from "./sync";
import { codeTheme } from "./theme";

interface Props {
  session: EditorSession;
  path: string;
  docs: CodeDocuments;
  /** The tab is showing (it takes the keyboard when it starts showing). */
  shown: boolean;
  /** ⌘W in the tab: close it (the workspace asks about unsaved changes). */
  onRequestClose: () => void;
  /** Text size, indentation, wrapping and whitespace (Editor → Settings…). */
  settings: CodeSettings;
}

/** Why the tab is warning: a save the engine refused, or a change on disk over unsaved typing. */
type Banner = "refused" | "changed";

type Status = { state: "loading" } | { state: "ready" } | { state: "failed"; error: string };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function CodePanel({ session, path, docs, shown, onRequestClose, settings }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView>(undefined);
  const disk = useRef<{ version: string; text: Text }>(undefined);
  const [status, setStatus] = useState<Status>({ state: "loading" });
  const [banner, setBanner] = useState<Banner>();
  const [problem, setProblem] = useState<string>();
  const [cursor, setCursor] = useState({ line: 1, col: 1 });
  const reload = useRef<() => Promise<void>>(async () => undefined);
  const settingsSlot = useRef(new Compartment());
  const latestSettings = useRef(settings);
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
          setBanner("refused");
          return false;
        }
        disk.current = { version: r.version, text: doc };
        setBanner(undefined);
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
            settingsSlot.current.of(codeExtensions(latestSettings.current)),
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
    // Takes the disk's text, keeping the cursor where it was (or at the end if the text shrank).
    const replace = (file: FileText) => {
      const v = view.current;
      if (v === undefined) return;
      const head = Math.min(v.state.selection.main.head, file.text.length);
      v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: file.text }, selection: { anchor: head } });
      disk.current = { version: file.version, text: v.state.doc };
      setBanner(undefined);
      markDirty(v.state.doc);
    };
    reload.current = async () => replace(await readFile(session, path));
    // Someone changed the file on disk (an agent, a terminal, another program).
    const stopWatching = session.onEvent((e) => {
      const paths = e["paths"];
      if (e.topic !== "file" || !Array.isArray(paths) || !paths.includes(path)) return;
      readFile(session, path)
        .then((file) => {
          const v = view.current;
          if (!live || v === undefined) return;
          const unsaved = disk.current !== undefined && !v.state.doc.eq(disk.current.text);
          const answer = onDiskChange(disk.current?.version, file.version, unsaved);
          if (answer === "reload") replace(file);
          // A refused save's warning already offers Reload and Overwrite: keep it.
          if (answer === "ask") setBanner((b) => b ?? "changed");
        })
        .catch(() => undefined);
    });
    overwrite.current = () => save(true);
    return () => {
      live = false;
      stopWatching();
      unregister();
      view.current?.destroy();
      view.current = undefined;
    };
    // `language` follows `path`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session, path, docs]);

  useEffect(() => {
    latestSettings.current = settings;
    view.current?.dispatch({ effects: settingsSlot.current.reconfigure(codeExtensions(settings)) });
  }, [settings]);

  useEffect(() => {
    if (shown && status.state === "ready") view.current?.focus();
  }, [shown, status.state]);

  return (
    <div style={{ display: "flex", flexDirection: "column", height: "100%", minHeight: 0, minWidth: 0 }}>
      {banner === "refused" && (
        <div role="alert" className="cn-code-banner">
          <span>This file changed on disk since you opened it. Saving would overwrite that change.</span>
          <Button onClick={() => void reload.current()}>Reload (lose my changes)</Button>
          <Button variant="danger" onClick={() => void overwrite.current()}>
            Overwrite
          </Button>
        </div>
      )}
      {banner === "changed" && (
        <div role="alert" className="cn-code-banner">
          <span>This file changed on disk, and you have unsaved changes here.</span>
          <Button onClick={() => void reload.current()}>Reload (lose my changes)</Button>
          <Button onClick={() => setBanner(undefined)}>Keep mine</Button>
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
