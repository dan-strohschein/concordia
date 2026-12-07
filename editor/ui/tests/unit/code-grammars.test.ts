// Our own highlighting (ADR-0384; M18 18.20): RON, Slang, WIT and Zig mark the right tokens.
import { type StreamParser, StringStream } from "@codemirror/language";

import { LANGUAGES } from "../../src/code/languages";
import { ron, slang, wit, zig } from "../../src/code/grammars/languages";

/** Each non-space token of `lines` with its style, as `text:style`. */
function tokens<S>(parser: StreamParser<S>, ...lines: string[]): string[] {
  const state = parser.startState?.(2) as S;
  const out: string[] = [];
  for (const line of lines) {
    const stream = new StringStream(line, 4, 2);
    while (!stream.eol()) {
      const style = parser.token(stream, state);
      const text = stream.current();
      if (text.trim() !== "") out.push(`${text}:${style ?? ""}`);
      stream.start = stream.pos;
    }
  }
  return out;
}

test("ron_marks_struct_names_fields_atoms_strings_and_comments", () => {
  expect(tokens(ron, 'Scene( name: "Town", // the hub', '  lights: [Some(2.5), None, true], raw: r#"a"b"#)')).toEqual([
    "Scene:typeName",
    "(:bracket",
    "name:propertyName",
    "::punctuation",
    '"Town":string',
    ",:punctuation",
    "// the hub:comment",
    "lights:propertyName",
    "::punctuation",
    "[:bracket",
    "Some:atom",
    "(:bracket",
    "2.5:number",
    "):bracket",
    ",:punctuation",
    "None:atom",
    ",:punctuation",
    "true:atom",
    "]:bracket",
    ",:punctuation",
    "raw:propertyName",
    "::punctuation",
    'r#"a"b"#:string',
    "):bracket",
  ]);
});

test("ron_block_comments_nest_across_lines", () => {
  expect(tokens(ron, "/* a /* b */", "still */ x: 1")).toEqual([
    "/* a /* b */:comment",
    "still */:comment",
    "x:propertyName",
    "::punctuation",
    "1:number",
  ]);
});

test("slang_marks_keywords_vector_types_attributes_and_calls", () => {
  expect(
    tokens(slang, '[shader("fragment")]', "float4 main(in float3 n : NORMAL) { return saturate(n.xyzz); }"),
  ).toEqual([
    // Slang's `[shader(...)]` reads as brackets and a call; `#[...]` is an attribute.
    "[:bracket",
    "shader:variableName.function",
    "(:bracket",
    '"fragment":string',
    "):bracket",
    "]:bracket",
    "float4:typeName",
    "main:variableName.function",
    "(:bracket",
    "in:keyword",
    "float3:typeName",
    "n:variableName",
    "::punctuation",
    "NORMAL:typeName",
    "):bracket",
    "{:bracket",
    "return:keyword",
    "saturate:variableName.function",
    "(:bracket",
    "n:variableName",
    ".:punctuation",
    "xyzz:variableName",
    "):bracket",
    ";:punctuation",
    "}:bracket",
  ]);
  expect(tokens(slang, "#[unroll]")).toEqual(["#[unroll]:meta"]);
});

test("wit_marks_its_keywords_and_types", () => {
  expect(tokens(wit, "record hit { at: list<f32>, who: option<string> } // a hit")).toEqual([
    "record:keyword",
    "hit:variableName",
    "{:bracket",
    "at:variableName",
    "::punctuation",
    "list:typeName",
    "<:operator",
    "f32:typeName",
    ">:operator",
    ",:punctuation",
    "who:variableName",
    "::punctuation",
    "option:typeName",
    "<:operator",
    "string:typeName",
    ">:operator",
    "}:bracket",
    "// a hit:comment",
  ]);
});

test("zig_marks_builtins_types_and_line_strings", () => {
  expect(tokens(zig, 'const std = @import("std");', "pub fn add(a: i32) u8 {", "\\\\ multi-line")).toEqual([
    "const:keyword",
    "std:variableName",
    "=:operator",
    "@import:macroName",
    "(:bracket",
    '"std":string',
    "):bracket",
    ";:punctuation",
    "pub:keyword",
    "fn:keyword",
    "add:variableName.function",
    "(:bracket",
    "a:variableName",
    "::punctuation",
    "i32:typeName",
    "):bracket",
    "u8:typeName",
    "{:bracket",
    "\\\\ multi-line:string",
  ]);
});

test("every_language_in_the_table_loads_its_highlighting", async () => {
  for (const [ext, language] of Object.entries(LANGUAGES)) {
    if (language.load === undefined) continue;
    expect(await language.load(), ext).toBeDefined();
  }
  const plain = Object.entries(LANGUAGES)
    .filter(([, l]) => l.load === undefined)
    .map(([e]) => e);
  expect(plain).toEqual(["txt"]);
});
