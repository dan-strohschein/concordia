// File → Import… (M18 18.30): choose the engine, pick its project file, see what a dry run
// (`import.scan`) would bring in, then import it as one undoable step (`import.run`).
import { useEffect, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import {
  defaultDest,
  describeSummary,
  destProblem,
  type Imported,
  parseImported,
  parseScan,
  refusal,
  type Scan,
  SOURCES,
  type SourceId,
  type SourcePicker,
} from "./sources";
import "./import.css";

type Check =
  { state: "idle" } | { state: "scanning" } | { state: "ready"; scan: Scan } | { state: "error"; message: string };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** How long typing pauses before the dry run. */
const SCAN_DELAY_MS = 300;

interface Props {
  session: EditorSession;
  /** The system picker; undefined in a browser, where the folder is typed. */
  picker: SourcePicker | undefined;
  onClose: () => void;
}

export function ImportDialog({ session, picker, onClose }: Props) {
  const [source, setSource] = useState<SourceId>("godot");
  const [path, setPath] = useState("");
  const [dest, setDest] = useState<string>();
  // The last dry run, with the inputs it answered.
  const [answer, setAnswer] = useState<{ key: string; check: Check }>();
  const [running, setRunning] = useState(false);
  const [done, setDone] = useState<Imported>();
  const [error, setError] = useState<string>();
  const into = dest ?? (path === "" ? "" : defaultDest(path));
  const marker = SOURCES.find((s) => s.id === source)?.marker ?? "";

  const folder = path.trim();
  const target = into.trim();
  const wanted = folder !== "" && destProblem(into) === undefined;
  const key = JSON.stringify([source, folder, target]);
  const check: Check = !wanted ? { state: "idle" } : answer?.key === key ? answer.check : { state: "scanning" };

  useEffect(() => {
    if (!wanted) return;
    let live = true;
    const timer = setTimeout(() => {
      session
        .call("import.scan", { format: source, source: folder, dest: target })
        .then((value) => live && setAnswer({ key, check: { state: "ready", scan: parseScan(value) } }))
        .catch((e: unknown) => live && setAnswer({ key, check: { state: "error", message: message(e) } }));
    }, SCAN_DELAY_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [session, source, folder, target, wanted, key]);

  const browse = () => {
    setError(undefined);
    picker?.(source)
      .then((folder) => folder !== undefined && setPath(folder))
      .catch((e: unknown) => setError(message(e)));
  };
  const run = () => {
    if (check.state !== "ready" || running) return;
    setRunning(true);
    setError(undefined);
    session
      .call("import.run", { format: source, source: path.trim(), dest: into.trim(), actor: EDITOR_ACTOR })
      .then((answer) => setDone(parseImported(answer)))
      .catch((e: unknown) => setError(message(e)))
      .finally(() => setRunning(false));
  };

  if (done !== undefined)
    return (
      <Dialog
        label="Import"
        onCancel={onClose}
        actions={
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        }
      >
        <h2 className="cn-settings-heading">Imported</h2>
        <p className="cn-import-status" role="status">
          {describeSummary(done.summary)} into {into.trim()} ({done.files_written} files written).
        </p>
        <p className="cn-settings-note">
          What didn't map exactly is listed in {done.report}. Edit → Undo takes the import back.
        </p>
      </Dialog>
    );

  return (
    <Dialog
      label="Import"
      onCancel={onClose}
      onSubmit={run}
      actions={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" disabled={check.state !== "ready" || running}>
            {running ? "Importing…" : "Import"}
          </Button>
        </>
      }
    >
      <h2 className="cn-settings-heading">Import from</h2>
      <div role="radiogroup" aria-label="Import from" className="cn-import-sources">
        {SOURCES.map((s) => (
          <button
            key={s.id}
            type="button"
            role="radio"
            aria-checked={s.id === source}
            disabled={s.soon === true}
            className="cn-import-source"
            data-soon={s.soon === true}
            title={s.soon ? "Coming soon" : undefined}
            onClick={() => s.id !== "unity" && setSource(s.id)}
          >
            <span className="cn-import-source-title">
              {s.title}
              {s.soon && <span className="cn-import-soon">Soon</span>}
            </span>
            <span className="cn-import-source-doc">{s.doc}</span>
          </button>
        ))}
      </div>
      <div className="cn-import-row">
        <span>Source</span>
        <input
          className="cn-field"
          aria-label="Source folder"
          value={path}
          placeholder={`The folder holding ${marker}`}
          onChange={(e) => setPath(e.target.value)}
        />
        <Button onClick={browse} disabled={picker === undefined}>
          Browse…
        </Button>
      </div>
      <div className="cn-import-row">
        <span>Import into</span>
        <input
          className="cn-field"
          aria-label="Destination folder"
          value={into}
          placeholder="imported/level1"
          onChange={(e) => setDest(e.target.value)}
        />
      </div>
      <Status path={path} dest={into} check={check} error={error} marker={marker} />
    </Dialog>
  );
}

/** The dry run's answer, or what's still missing. */
function Status({
  path,
  dest,
  check,
  error,
  marker,
}: {
  path: string;
  dest: string;
  check: Check;
  error?: string | undefined;
  marker: string;
}) {
  const problem = path.trim() === "" ? undefined : destProblem(dest);
  const text =
    error ??
    problem ??
    (check.state === "error"
      ? refusal(check.message, marker)
      : check.state === "scanning"
        ? "Reading the source…"
        : check.state === "ready"
          ? `Will import ${describeSummary(check.scan.summary)}.`
          : `Choose the ${marker} file to import.`);
  const bad = error !== undefined || problem !== undefined || check.state === "error";
  const report = check.state === "ready" ? check.scan.report.summary : undefined;
  const notes = report === undefined ? [] : reportNotes(report);
  return (
    <div className="cn-import-status" role="status" data-state={bad ? "error" : check.state}>
      <p>{text}</p>
      {notes.length > 0 && <p className="cn-settings-note">{notes.join(" · ")}</p>}
    </div>
  );
}

/** The report's counts worth knowing before importing. */
function reportNotes(r: Scan["report"]["summary"]): string[] {
  return [
    r.approximated > 0 && `${r.approximated} approximated`,
    r.dropped > 0 && `${r.dropped} dropped`,
    r.needs_agent > 0 && `${r.needs_agent} left for an agent`,
    r.blocked > 0 && `${r.blocked} blocked`,
  ].filter((n): n is string => typeof n === "string");
}
