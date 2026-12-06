// The window's status bar: a thin strip under everything; the last frame's cost sits on its right.
import type { EditorSession } from "../engine/session";
import { RenderStatsReadout } from "../viewport/RenderStatsReadout";
import "./shell.css";

/** The status bar across the bottom of the window. */
export function StatusBar({ session }: { session: EditorSession }) {
  return (
    <footer aria-label="Status bar" className="cn-statusbar">
      <span style={{ flex: 1 }} />
      <RenderStatsReadout session={session} />
    </footer>
  );
}
