// The loading screen while the engine starts (ADR-0382; M18 18.12), or why it couldn't.
import "./shell.css";

interface Props {
  project: string;
  error?: string | undefined;
  /** What is happening to the project (default "Opening"). */
  action?: string;
  /** Cover the editor while it relaunches, instead of being the whole page. */
  overlay?: boolean;
}

export function LoadingScreen({ project, error, action = "Opening", overlay = false }: Props) {
  return (
    <div className={overlay ? "cn-loading cn-loading-overlay" : "cn-loading"}>
      <span className="cn-brand">CONCORDIA</span>
      {error === undefined ? (
        <div role="status" aria-live="polite" className="cn-loading-status">
          <span className="cn-spinner" aria-hidden="true" />
          {action} {project === "" ? "the project" : project}…
        </div>
      ) : (
        <div role="alert" className="cn-loading-error">
          <strong>{project === "" ? "The project" : project} could not open.</strong>
          <span>{error}</span>
        </div>
      )}
    </div>
  );
}
