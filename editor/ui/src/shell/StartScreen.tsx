// The project start screen (ADR-0382; M18 18.13): no project is open. Open a project folder or a
// recent one; the editor then relaunches on it behind the loading screen.
import { useState } from "react";

import type { RecentProjects } from "../files/recent";
import { Button } from "../ui/Button";
import { LoadingScreen } from "./Loading";
import { projectName, type ProjectShell } from "./projectShell";
import "./shell.css";

export function StartScreen({ shell, recent }: { shell: ProjectShell; recent: RecentProjects }) {
  const [opening, setOpening] = useState<string>();
  const [refused, setRefused] = useState<string>();
  const open = (path: string) => {
    setOpening(path);
    shell.switchTo(path).catch((e: unknown) => {
      setOpening(undefined);
      setRefused(e instanceof Error ? e.message : String(e));
    });
  };
  const pick = () => {
    setRefused(undefined);
    shell
      .pick()
      .then((path) => path !== undefined && open(path))
      .catch((e: unknown) => setRefused(e instanceof Error ? e.message : String(e)));
  };
  if (opening !== undefined) return <LoadingScreen project={projectName(opening)} />;
  const projects = recent.list();
  return (
    <main className="cn-start" aria-label="Start">
      <span className="cn-brand">CONCORDIA</span>
      <div className="cn-start-actions">
        <Button variant="primary" onClick={pick}>
          Open Project…
        </Button>
      </div>
      {refused !== undefined && (
        <p role="alert" className="cn-loading-error">
          {refused}
        </p>
      )}
      <section aria-label="Recent projects" className="cn-start-recent">
        <h2>Recent projects</h2>
        {projects.length === 0 ? (
          <p>No recent projects yet.</p>
        ) : (
          <ul>
            {projects.map((path) => (
              <li key={path}>
                <button type="button" className="cn-menu-item cn-focusable" title={path} onClick={() => open(path)}>
                  <strong>{projectName(path)}</strong>
                  <small>{path}</small>
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
    </main>
  );
}
