// Help → Code Editor Keys (ADR-0384): the code tab's keys.
import { KeysDialog } from "./KeysDialog";

/** [action, keys] rows. */
export const CODE_KEYS: readonly (readonly [string, string])[] = [
  ["Open", "Double-click a text file in the FileSystem dock; ⌥ + double-click opens a scene or graph as text"],
  ["Save", "⌘S (Edit → Save All Files saves every code tab)"],
  ["Build & Reload", "⌘B in a script module's file: saves, builds with cargo, reloads; click an error to jump to it"],
  ["Undo / Redo", "⌘Z / ⇧⌘Z: the tab's own typing, never the scene's history"],
  ["Close", "⌘W, or the tab's ×; a ● means unsaved changes, and closing asks first"],
  ["Find / Replace", "⌘F opens find and replace; Enter / ⇧Enter step through the matches"],
  ["Go to line", "⌥⌘G"],
  ["Select next match", "⌘D"],
  ["Indent", "Tab / ⇧Tab"],
  ["Comment", "⌘/"],
  ["Fold", "⌥⌘[ / ⌥⌘]"],
  ["Multiple cursors", "⌘ + click adds a cursor; ⌥-drag selects a column"],
];

export function CodeKeys({ onClose }: { onClose: () => void }) {
  return (
    <KeysDialog
      title="Code Editor Keys"
      rows={CODE_KEYS}
      note="Text size, tab size, spaces or tabs, word wrap and whitespace: Editor → Settings…"
      onClose={onClose}
    />
  );
}
