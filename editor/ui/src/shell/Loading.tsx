// The loading screen while the engine starts (ADR-0382; M18 18.12), or why it couldn't.
import "./shell.css";

export function LoadingScreen({ project, error }: { project: string; error?: string | undefined }) {
  return (
    <div className="cn-loading">
      <span className="cn-brand">CONCORDIA</span>
      {error === undefined ? (
        <div role="status" aria-live="polite" className="cn-loading-status">
          <span className="cn-spinner" aria-hidden="true" />
          Opening {project === "" ? "the project" : project}…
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
