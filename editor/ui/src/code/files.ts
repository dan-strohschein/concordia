// The engine's `file.read` and `file.write` (ADR-0384), checked at the boundary.
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";

/** A file as a code tab holds it: its text and the version on disk it came from. */
export interface FileText {
  text: string;
  version: string;
}

/** What a save did: written, or refused because the file changed on disk (its version now). */
export interface SaveResult {
  saved: boolean;
  version: string;
}

const str = (v: unknown, what: string): string => {
  if (typeof v !== "string") throw new TypeError(`file: ${what} is not a string`);
  return v;
};

/** Reads `path` from the project. */
export async function readFile(session: EditorSession, path: string): Promise<FileText> {
  const r = await session.call<Record<string, unknown>>("file.read", { path });
  return { text: str(r["text"], "text"), version: str(r["version"], "version") };
}

/** Saves `text` to `path` unless it changed on disk since `version` (or `force`). */
export async function writeFile(
  session: EditorSession,
  path: string,
  text: string,
  version: string | undefined,
  force = false,
): Promise<SaveResult> {
  const r = await session.call<Record<string, unknown>>("file.write", {
    path,
    text,
    ...(version === undefined ? {} : { version }),
    ...(force ? { force } : {}),
    actor: EDITOR_ACTOR,
  });
  if (typeof r["saved"] !== "boolean") throw new TypeError("file: saved is not a boolean");
  return { saved: r["saved"], version: str(r["version"], "version") };
}
