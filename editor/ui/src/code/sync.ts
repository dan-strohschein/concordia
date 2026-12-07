// What a code tab does when its file changes on disk (ADR-0384): nothing if it already holds that
// text, reload quietly if it has no unsaved changes, or ask when it does.

/** The tab's answer to a change on disk. */
export type DiskChange = "ignore" | "reload" | "ask";

/** `held`: the version the tab last read or saved; `disk`: the version on disk now. */
export function onDiskChange(held: string | undefined, disk: string, unsaved: boolean): DiskChange {
  if (held === disk) return "ignore";
  return unsaved ? "ask" : "reload";
}
