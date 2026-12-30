// Help → Viewport Controls (ADR-0383): every way to move the editor camera.
import { KeysDialog } from "./KeysDialog";

/** [move, how] rows, mouse first. */
export const CONTROLS: readonly (readonly [string, string])[] = [
  ["Orbit", "Middle-drag, or Alt + left-drag"],
  ["Pan", "Two-finger swipe on a trackpad; Shift + middle-drag, or Shift + Alt + left-drag"],
  ["Zoom", "Scroll wheel, or pinch on a trackpad"],
  ["Fly", "Hold the right button and move the mouse to look; W / A / S / D move, Q / E down and up, Shift faster"],
  ["Focus", "F: frame the selected entity"],
  ["Views", "View menu: front, right, top, isometric, orthographic"],
  [
    "Playing",
    "While the game plays, click its picture to give it the keyboard; Esc or a click elsewhere gives it back",
  ],
  ["Tools", "Click selects; Q / W / E / R: Select, Move, Rotate, Scale"],
];

export function ViewportControls({ onClose }: { onClose: () => void }) {
  return (
    <KeysDialog
      title="Viewport Controls"
      rows={CONTROLS}
      note="Sensitivity, zoom direction, what a trackpad swipe does and fly speed: Editor → Settings…"
      onClose={onClose}
    />
  );
}
