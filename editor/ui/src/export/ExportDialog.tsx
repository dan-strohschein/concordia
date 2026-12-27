// File → Export… (M19 19.9): package the game for this computer's platform with `package.build`,
// which takes minutes and carries on when the dialog closes, then show its report.
import { useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";
import { destProblem } from "../import/sources";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { ExportReport } from "./ExportReport";
import { DEFAULT_OUT, finishedPackage, packageStatus, type PackageReport, startPackage } from "./package";
import "./export.css";

type Stage =
  | { stage: "options"; error?: string }
  | { stage: "building"; out: string }
  | { stage: "done"; out: string; report: PackageReport };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

interface Props {
  session: EditorSession;
  onClose: () => void;
}

export function ExportDialog({ session, onClose }: Props) {
  const [stage, setStage] = useState<Stage>({ stage: "options" });
  const [out, setOut] = useState(DEFAULT_OUT);
  const [dev, setDev] = useState(false);
  const [last, setLast] = useState<{ out: string; report: PackageReport }>();
  const [starting, setStarting] = useState(false);
  const building = stage.stage === "building" ? stage.out : undefined;

  // A build started earlier may still be running, or have ended while the dialog was closed.
  useEffect(() => {
    let live = true;
    packageStatus(session)
      .then(({ out, running, report }) => {
        if (!live) return;
        if (running !== undefined) setStage({ stage: "building", out: running });
        else if (report !== undefined) setLast({ out, report });
      })
      .catch((e: unknown) => live && setStage({ stage: "options", error: message(e) }));
    return () => {
      live = false;
    };
  }, [session]);

  // Asks once at the start too: a build can finish before this listens.
  useEffect(() => {
    if (building === undefined) return;
    let live = true;
    const ask = () => {
      packageStatus(session, building)
        .then(({ running, report, error }) => {
          if (!live || running === building) return;
          if (report !== undefined) setStage({ stage: "done", out: building, report });
          else setStage({ stage: "options", error: error ?? "The build left no report." });
        })
        .catch((e: unknown) => live && setStage({ stage: "options", error: message(e) }));
    };
    const stop = session.onEvent((e) => {
      if (finishedPackage(e) === building) ask();
    });
    ask();
    return () => {
      live = false;
      stop();
    };
  }, [session, building]);

  const problem = destProblem(out, "export", DEFAULT_OUT);
  const run = () => {
    if (problem !== undefined || starting) return;
    setStarting(true);
    startPackage(session, { out: out.trim(), dev })
      .then((into) => setStage({ stage: "building", out: into }))
      .catch((e: unknown) => setStage({ stage: "options", error: message(e) }))
      .finally(() => setStarting(false));
  };

  if (stage.stage === "done")
    return (
      <Dialog
        label="Export"
        onCancel={onClose}
        actions={
          <>
            <Button onClick={() => setStage({ stage: "options" })}>Export again</Button>
            <Button variant="primary" onClick={onClose}>
              Done
            </Button>
          </>
        }
      >
        <ExportReport out={stage.out} report={stage.report} />
      </Dialog>
    );

  if (stage.stage === "building")
    return (
      <Dialog label="Export" onCancel={onClose} actions={<Button onClick={onClose}>Hide</Button>}>
        <h2 className="cn-settings-heading">Exporting</h2>
        <p className="cn-export-status" role="status">
          Building the game into {stage.out}. This can take minutes. You can keep working: File → Export… has the report
          when it is done.
        </p>
      </Dialog>
    );

  return (
    <Dialog
      label="Export"
      onCancel={onClose}
      onSubmit={run}
      actions={
        <>
          {last !== undefined && <Button onClick={() => setStage({ stage: "done", ...last })}>Last report</Button>}
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" disabled={problem !== undefined || starting}>
            Export
          </Button>
        </>
      }
    >
      <h2 className="cn-settings-heading">Export the game</h2>
      <p className="cn-settings-note">Builds a game for this computer's platform from what is saved on disk.</p>
      <label className="cn-export-row">
        <span>Export into</span>
        <input
          className="cn-field"
          aria-label="Output folder"
          value={out}
          placeholder={DEFAULT_OUT}
          onChange={(e) => setOut(e.target.value)}
        />
      </label>
      <label className="cn-export-row">
        <span>Dev build</span>
        <span className="cn-export-check">
          <input type="checkbox" aria-label="Dev build" checked={dev} onChange={(e) => setDev(e.target.checked)} />
          <span className="cn-settings-note">Agents and tests on this computer can drive it. Not for players.</span>
        </span>
      </label>
      <p className="cn-export-status" role="status" data-state={stage.error || problem ? "error" : "idle"}>
        {stage.error ?? problem ?? ""}
      </p>
    </Dialog>
  );
}
