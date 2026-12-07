// A code tab (ADR-0384): one project text file in CodeMirror, with its own undo history. Save goes
// through the engine's `file.write`, which refuses when the file changed on disk since it was read.
import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab, redo, undo } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap, indentOnInput } from "@codemirror/language";
import { type Diagnostic as LintDiagnostic, lintGutter, setDiagnostics } from "@codemirror/lint";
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
import {
  type BuildEvent,
  buildSummary,
  type Diagnostic,
  moduleFor,
  positionOf,
  readBuildEvent,
  type ScriptModule,
  scriptModules,
  startBuild,
} from "./build";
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
  /** Opens another project file in a code tab (a build error elsewhere in the module). */
  onOpenFile?: (path: string) => void;
}

type Finished = Extract<BuildEvent, { event: "finished" }>;

/** The most build messages listed under the Build & Reload bar. */
const LISTED = 8;

/** Why the tab is warning: a save the engine refused, or a change on disk over unsaved typing. */
type Banner = "refused" | "changed";

type Status = { state: "loading" } | { state: "ready" } | { state: "failed"; error: string };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function CodePanel({ session, path, docs, shown, onRequestClose, settings, onOpenFile }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView>(undefined);
  const disk = useRef<{ version: string; text: Text }>(undefined);
  const [status, setStatus] = useState<Status>({ state: "loading" });
  const [banner, setBanner] = useState<Banner>();
  const [problem, setProblem] = useState<string>();
  const [cursor, setCursor] = useState({ line: 1, col: 1 });
  const reload = useRef<() => Promise<void>>(async () => undefined);
  const settingsSlot = useRef(new Compartment());
  const build = useRef<() => Promise<void>>(async () => undefined);
  const [module, setModule] = useState<ScriptModule>();
  const [building, setBuilding] = useState(false);
  const [built, setBuilt] = useState<Finished>();
  const [buildProblem, setBuildProblem] = useState<string>();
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
              { key: "Mod-b", preventDefault: true, run: () => (void build.current(), true) },
              ...closeBracketsKeymap,
              ...defaultKeymap,
              ...searchKeymap,
              ...historyKeymap,
              ...foldKeymap,
              indentWithTab,
            ]),
            lintGutter(),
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

  // Build & Reload (ADR-0384): for files in a script module's crate.
  useEffect(() => {
    let live = true;
    const refresh = () =>
      scriptModules(session)
        .then((all) => live && setModule(moduleFor(path, all)))
        .catch(() => undefined);
    refresh();
    const stop = session.onEvent((e) => {
      const b = readBuildEvent(e);
      if (b === undefined) return;
      if (b.event === "started") return setBuilding(true);
      setBuilding(false);
      setBuilt(b);
      refresh();
      const v = view.current;
      if (v === undefined) return;
      const mine: LintDiagnostic[] = b.diagnostics
        .filter((d) => d.path === path)
        .map((d) => {
          const from = positionOf(v.state.doc, d.line, d.column);
          // Underline the word the compiler points at (a point is easy to miss).
          const to = v.state.wordAt(from)?.to ?? Math.min(from + 1, v.state.doc.lineAt(from).to);
          return { from, to, severity: d.severity, message: d.message };
        });
      v.dispatch(setDiagnostics(v.state, mine));
    });
    build.current = async () => {
      setBuildProblem(undefined);
      if (docs.unsaved().has(path) && !(await docs.actionsFor(path)?.save())) return;
      await startBuild(session, path).catch((e: unknown) => setBuildProblem(message(e)));
    };
    return () => {
      live = false;
      stop();
    };
  }, [session, path, docs]);

  const jump = (d: Diagnostic) => {
    const v = view.current;
    if (d.path !== path) return onOpenFile?.(d.path);
    if (v === undefined) return;
    v.dispatch({ selection: { anchor: positionOf(v.state.doc, d.line, d.column) }, scrollIntoView: true });
    v.focus();
  };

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
      {module !== undefined && (
        <div className="cn-code-build" aria-label="Build and reload">
          <Button onClick={() => void build.current()} disabled={building}>
            {building ? "Building…" : "Build & Reload"}
          </Button>
          <span data-tone={built === undefined ? undefined : built.ok && built.reloaded ? "ok" : "fault"}>
            {buildProblem ??
              (building ? `Building ${module.path}…` : built ? buildSummary(built) : `⌘B builds ${module.path}`)}
          </span>
          {!building && built !== undefined && built.diagnostics.length > 0 && (
            <ul aria-label="Build messages">
              {built.diagnostics.slice(0, LISTED).map((d, i) => (
                <li key={i}>
                  <button type="button" data-severity={d.severity} onClick={() => jump(d)}>
                    {d.path}:{d.line}:{d.column} {d.message}
                  </button>
                </li>
              ))}
              {built.diagnostics.length > LISTED && <li>…and {built.diagnostics.length - LISTED} more in Output</li>}
            </ul>
          )}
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
