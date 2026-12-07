// Help → Viewport Controls (ADR-0383): every way to move the editor camera.
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import "./shell.css";

/** [move, how] rows, mouse first. */
export const CONTROLS: readonly (readonly [string, string])[] = [
  ["Orbit", "Middle-drag, or Alt + left-drag"],
  ["Pan", "Two-finger swipe on a trackpad; Shift + middle-drag, or Shift + Alt + left-drag"],
  ["Zoom", "Scroll wheel, or pinch on a trackpad"],
  ["Fly", "Hold the right button and move the mouse to look; W / A / S / D move, Q / E down and up, Shift faster"],
  ["Focus", "F: frame the selected entity"],
  ["Views", "View menu: front, right, top, isometric, orthographic"],
  ["Tools", "Click selects; Q / W / E / R: Select, Move, Rotate, Scale"],
];

export function ViewportControls({ onClose }: { onClose: () => void }) {
  return (
    <Dialog
      label="Viewport Controls"
      onCancel={onClose}
      actions={
        <Button variant="primary" onClick={onClose}>
          Done
        </Button>
      }
    >
      <h2 className="cn-settings-heading">Viewport Controls</h2>
      <dl className="cn-controls">
        {CONTROLS.map(([move, how]) => (
          <div key={move}>
            <dt>{move}</dt>
            <dd>{how}</dd>
          </div>
        ))}
      </dl>
      <p className="cn-settings-note">
        Sensitivity, zoom direction, what a trackpad swipe does and fly speed: Editor → Settings…
      </p>
    </Dialog>
  );
}
