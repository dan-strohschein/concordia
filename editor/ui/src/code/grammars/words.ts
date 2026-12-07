// One small tokenizer for the C-family-looking languages CodeMirror has no pack for (RON, Slang,
// WIT, Zig): comments, strings, numbers, and words sorted into keywords, types, atoms and builtins.
// Written from each language's public description (ADR-0384; clean room).
import type { StreamParser, StringStream } from "@codemirror/language";

/** What a language's words and comments are. */
export interface WordsSpec {
  name: string;
  keywords: readonly string[];
  types?: readonly string[];
  atoms?: readonly string[];
  /** Words starting with this character are builtins (`@import` in Zig). */
  builtinPrefix?: string;
  /** Capitalised words are types (RON's struct names, Slang's and Zig's conventions). */
  capitalisedTypes?: boolean;
  /** `name:` is a field name (RON). */
  fieldColons?: boolean;
  /** `#[...]` and `#![...]` are attributes (RON's `#![enable(...)]`). */
  attributes?: boolean;
  /** Rust-style raw strings `r#"..."#` (RON). */
  rawStrings?: boolean;
  /** Zig's `\\` multi-line string lines. */
  lineStrings?: boolean;
  /** Line comment marker; `//` by default. */
  lineComment?: string;
  /** Nesting block comments, as in Rust and RON; on by default. */
  blockComments?: boolean;
}

interface State {
  /** Open block comment depth. */
  comment: number;
  /** Inside a raw string closed by `"` and this many `#`. */
  raw: number | undefined;
}

const NUMBER = /^(?:0x[\da-fA-F_]+|0b[01_]+|0o[0-7_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)(?:[a-zA-Z]\w*)?/;

function blockComment(stream: StringStream, state: State): string {
  while (!stream.eol()) {
    if (stream.match("/*")) state.comment += 1;
    else if (stream.match("*/")) state.comment -= 1;
    else stream.next();
    if (state.comment === 0) break;
  }
  return "comment";
}

function rawString(stream: StringStream, state: State): string {
  const close = `"${"#".repeat(state.raw ?? 0)}`;
  while (!stream.eol()) {
    if (stream.match(close)) {
      state.raw = undefined;
      return "string";
    }
    stream.next();
  }
  return "string";
}

function quoted(stream: StringStream, quote: string): string {
  let escaped = false;
  for (let c = stream.next(); c !== undefined && c !== null; c = stream.next()) {
    if (c === quote && !escaped) break;
    escaped = !escaped && c === "\\";
  }
  return quote === "'" ? "character" : "string";
}

/** A stream parser for the language `spec` describes. */
export function wordsLanguage(spec: WordsSpec): StreamParser<State> {
  const keywords = new Set(spec.keywords);
  const types = new Set(spec.types ?? []);
  const atoms = new Set(spec.atoms ?? []);
  const line = spec.lineComment ?? "//";
  const blocks = spec.blockComments ?? true;
  return {
    name: spec.name,
    startState: () => ({ comment: 0, raw: undefined }),
    copyState: (s) => ({ ...s }),
    token(stream, state) {
      if (state.comment > 0) return blockComment(stream, state);
      if (state.raw !== undefined) return rawString(stream, state);
      if (stream.eatSpace()) return null;
      if (stream.match(line)) {
        stream.skipToEnd();
        return "comment";
      }
      if (blocks && stream.match("/*")) {
        state.comment = 1;
        return blockComment(stream, state);
      }
      if (spec.lineStrings === true && stream.match("\\\\")) {
        stream.skipToEnd();
        return "string";
      }
      if (spec.rawStrings === true) {
        const raw = stream.match(/^r(#*)"/);
        if (raw && typeof raw === "object") {
          state.raw = raw[1]?.length ?? 0;
          return rawString(stream, state);
        }
      }
      if (spec.attributes === true && stream.match(/^#!?\[/)) {
        stream.skipTo("]");
        stream.next();
        return "meta";
      }
      const c = stream.peek();
      if (c === '"' || c === "'") {
        stream.next();
        return quoted(stream, c);
      }
      if (spec.builtinPrefix !== undefined && c === spec.builtinPrefix) {
        stream.next();
        stream.match(/^\w+/);
        return "macroName";
      }
      if (stream.match(NUMBER)) return "number";
      const word = stream.match(/^[A-Za-z_]\w*/);
      if (word && typeof word === "object") {
        const w = word[0];
        if (keywords.has(w)) return "keyword";
        if (atoms.has(w)) return "atom";
        if (types.has(w)) return "typeName";
        if (spec.fieldColons === true && stream.match(/^\s*:(?!:)/, false)) return "propertyName";
        if (stream.match(/^\s*\(/, false) && !(spec.capitalisedTypes === true && /^[A-Z]/.test(w)))
          return "variableName.function";
        if (spec.capitalisedTypes === true && /^[A-Z]/.test(w)) return "typeName";
        return "variableName";
      }
      if (stream.match(/^[{}()[\]]/)) return "bracket";
      if (stream.match(/^[,;:.]/)) return "punctuation";
      if (stream.match(/^[-+*/%=<>!&|^~?]+/)) return "operator";
      stream.next();
      return null;
    },
  };
}
