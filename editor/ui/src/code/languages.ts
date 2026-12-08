// Which files a code tab opens and how each is highlighted (ADR-0384). The extensions match the
// engine's `file.read` list (`TEXT_EXTENSIONS` in concordia-api's methods/file.rs).
import type { Extension } from "@codemirror/state";

/** A language: its name for the status line and how to load its highlighting. */
export interface Language {
  name: string;
  load?: Loader;
}

/** Loads a language's highlighting. */
type Loader = () => Promise<Extension>;

type Parser = Parameters<typeof import("@codemirror/language").StreamLanguage.define>[0];

/** A stream-parsed language (CodeMirror's legacy modes and our own grammars). */
const stream = async (pick: () => Promise<Parser>) => {
  const { StreamLanguage } = await import("@codemirror/language");
  return StreamLanguage.define(await pick());
};
const legacy =
  (mode: string, name: string): Loader =>
  () =>
    stream(async () => {
      const modes: Record<string, () => Promise<Record<string, unknown>>> = {
        toml: () => import("@codemirror/legacy-modes/mode/toml"),
        go: () => import("@codemirror/legacy-modes/mode/go"),
        swift: () => import("@codemirror/legacy-modes/mode/swift"),
        wast: () => import("@codemirror/legacy-modes/mode/wast"),
      };
      const loaded = await modes[mode]?.();
      return loaded?.[name] as Parser;
    });
const ours =
  (name: "ron" | "slang" | "wit" | "zig"): Loader =>
  () =>
    stream(async () => (await import("./grammars/languages"))[name] as Parser);
const cpp: Loader = async () => (await import("@codemirror/lang-cpp")).cpp();
const js =
  (typescript: boolean): Loader =>
  async () =>
    (await import("@codemirror/lang-javascript")).javascript({ typescript });

/** Markdown, with a YAML frontmatter block (Studio role files) highlighted as YAML. */
const markdown: Loader = async () => {
  const [{ markdown: md }, { yamlFrontmatter }] = await Promise.all([
    import("@codemirror/lang-markdown"),
    import("@codemirror/lang-yaml"),
  ]);
  return yamlFrontmatter({ content: md() });
};
const yaml: Loader = async () => (await import("@codemirror/lang-yaml")).yaml();

const PLAIN: Language = { name: "Plain Text" };

/** Every text extension a code tab opens, by extension. */
export const LANGUAGES: Readonly<Record<string, Language>> = {
  rs: { name: "Rust", load: async () => (await import("@codemirror/lang-rust")).rust() },
  ron: { name: "RON", load: ours("ron") },
  toml: { name: "TOML", load: legacy("toml", "toml") },
  slang: { name: "Slang", load: ours("slang") },
  wit: { name: "WIT", load: ours("wit") },
  md: { name: "Markdown", load: markdown },
  json: { name: "JSON", load: async () => (await import("@codemirror/lang-json")).json() },
  yaml: { name: "YAML", load: yaml },
  yml: { name: "YAML", load: yaml },
  txt: PLAIN,
  c: { name: "C", load: cpp },
  h: { name: "C", load: cpp },
  cc: { name: "C++", load: cpp },
  cpp: { name: "C++", load: cpp },
  hpp: { name: "C++", load: cpp },
  zig: { name: "Zig", load: ours("zig") },
  ts: { name: "TypeScript", load: js(true) },
  js: { name: "JavaScript", load: js(false) },
  go: { name: "Go", load: legacy("go", "go") },
  swift: { name: "Swift", load: legacy("swift", "swift") },
  wat: { name: "WebAssembly Text", load: legacy("wast", "wast") },
  lock: { name: "TOML", load: legacy("toml", "toml") },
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
