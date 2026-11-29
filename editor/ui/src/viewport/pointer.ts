// A tool that takes the viewport's left button instead of picking (e.g. the garment brush): the
// viewport forwards presses, moves and releases with the view they look through.
import type { View } from "./camera";

/** A pointer position in the viewport, with the view it looks through. */
export interface Pointer {
  view: View;
  x: number;
  y: number;
  width: number;
  height: number;
}

/** What the viewport forwards to a pointer tool; each resolves once the engine has drawn it. */
export interface PointerTool {
  down(p: Pointer): Promise<void>;
  move(p: Pointer): Promise<void>;
  up(): Promise<void>;
}
