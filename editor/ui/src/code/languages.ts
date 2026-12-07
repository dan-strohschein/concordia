// Which files a code tab opens and how each is highlighted (ADR-0384). The extensions match the
// engine's `file.read` list (`TEXT_EXTENSIONS` in concordia-api's methods/file.rs).
import type { Extension } from "@codemirror/state";

/** A language: its name for the status line and how to load its highlighting. */
export interface Language {
  name: string;
  load?: () => Promise<Extension>;
}

const legacy = async (
  pick: () => Promise<Parameters<typeof import("@codemirror/language").StreamLanguage.define>[0]>,
) => {
  const { StreamLanguage } = await import("@codemirror/language");
  return StreamLanguage.define(await pick());
};

const PLAIN: Language = { name: "Plain Text" };

/** Every text extension a code tab opens, by extension. */
export const LANGUAGES: Readonly<Record<string, Language>> = {
  rs: { name: "Rust", load: async () => (await import("@codemirror/lang-rust")).rust() },
  toml: { name: "TOML", load: () => legacy(async () => (await import("@codemirror/legacy-modes/mode/toml")).toml) },
  json: { name: "JSON", load: async () => (await import("@codemirror/lang-json")).json() },
  md: { name: "Markdown", load: async () => (await import("@codemirror/lang-markdown")).markdown() },
  ron: { name: "RON" },
  slang: { name: "Slang" },
  wit: { name: "WIT" },
  yaml: { name: "YAML" },
  yml: { name: "YAML" },
  txt: PLAIN,
  c: { name: "C" },
  h: { name: "C" },
  cc: { name: "C++" },
  cpp: { name: "C++" },
  hpp: { name: "C++" },
  zig: { name: "Zig" },
  ts: { name: "TypeScript" },
  go: { name: "Go" },
  swift: { name: "Swift" },
  js: { name: "JavaScript" },
  wat: { name: "WebAssembly Text" },
  lock: PLAIN,
};

/** The extension of `path` (`scripts/a/src/lib.rs` → `rs`), lower-cased; "" without one. */
export function extensionOf(path: string): string {
  const name = path.split("/").pop() ?? "";
  const dot = name.lastIndexOf(".");
  return dot <= 0 ? "" : name.slice(dot + 1).toLowerCase();
}

/** True when a code tab can open `path`: a known text extension, outside hidden folders. */
export function isCodeFile(path: string): boolean {
  if (path.trim() === "" || path.split("/").some((part) => part.startsWith(".") || part === "")) return false;
  return Object.hasOwn(LANGUAGES, extensionOf(path));
}

/** The language for `path` (plain text when unknown). */
export function languageOf(path: string): Language {
  return LANGUAGES[extensionOf(path)] ?? PLAIN;
}
