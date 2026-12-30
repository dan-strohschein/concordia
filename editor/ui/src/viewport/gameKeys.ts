// Which keys the game hears: the engine's key for a browser key press, and the keys held down.
import type { InputEvent, KeyCode } from "../api/generated/InputEvent";

/** Browser codes the engine names the same way (`KeyCode`); letters are `KeyA` there and `A` here. */
const SAME_NAME: ReadonlySet<string> = new Set<KeyCode>([
  ...(["Space", "Enter", "Escape", "Tab", "Backspace", "Delete", "Minus", "Equal", "Comma", "Period"] as const),
  ...(["Slash", "BracketLeft", "BracketRight", "Backslash", "NumpadEnter"] as const),
  ...(["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "PageUp", "PageDown", "Home", "End"] as const),
  ...(["ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "AltLeft", "AltRight"] as const),
]);

/** The engine's key for a browser `KeyboardEvent.code`; undefined for keys it does not name. */
export function gameKey(code: string): KeyCode | undefined {
  const letter = /^Key([A-Z])$/.exec(code)?.[1];
  if (letter !== undefined) return letter as KeyCode;
  const known = /^Digit\d$/.test(code) || /^F([1-9]|1[0-2])$/.test(code) || SAME_NAME.has(code);
  return known ? (code as KeyCode) : undefined;
}

type KeyPress = Pick<KeyboardEvent, "code" | "metaKey" | "ctrlKey">;

/** True for the editor's own shortcuts: with ⌘, or with Ctrl where there is no ⌘. */
export function isShortcut(e: KeyPress, mac: boolean): boolean {
  if (e.metaKey || e.code.startsWith("Meta")) return true;
  return !mac && e.ctrlKey && !e.code.startsWith("Control");
}

/** The keys the game holds down, so that every press it hears also ends. */
export class HeldKeys {
  private readonly held = new Set<KeyCode>();

  /** The event for a press; a repeat of a held key is an echo. */
  down(key: KeyCode): InputEvent {
    const echo = this.held.has(key);
    this.held.add(key);
    return { Key: echo ? { key, pressed: true, echo } : { key, pressed: true } };
  }

  /** The event for a release; undefined when the game never heard the press. */
  up(key: KeyCode): InputEvent | undefined {
    return this.held.delete(key) ? { Key: { key, pressed: false } } : undefined;
  }

  /** Lets go of everything. */
  clear(): InputEvent[] {
    const all = [...this.held].map((key): InputEvent => ({ Key: { key, pressed: false } }));
    this.held.clear();
    return all;
  }
}
