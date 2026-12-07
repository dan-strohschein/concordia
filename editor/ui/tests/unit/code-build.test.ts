// Build & Reload in code tabs (ADR-0384; M18 18.22): finding a file's module, reading build
// events, the summary line, and placing compiler messages.
import { Text } from "@codemirror/state";

import { buildSummary, moduleFor, positionOf, readBuildEvent, type ScriptModule } from "../../src/code/build";

const modules: ScriptModule[] = [
  { path: "build/hero.wasm", kind: "wasm", crateDir: "scripts/hero", loaded: true },
  { path: "build/old.wasm", kind: "wasm", loaded: false, error: "missing" },
  { path: "graphs/door.graph.ron", kind: "graph", loaded: true },
];

test("a_file_belongs_to_the_module_whose_crate_holds_it", () => {
  expect(moduleFor("scripts/hero/src/lib.rs", modules)?.path).toBe("build/hero.wasm");
  expect(moduleFor("scripts/hero/Cargo.toml", modules)?.path).toBe("build/hero.wasm");
  expect(moduleFor("scripts/heroic/src/lib.rs", modules)).toBeUndefined();
  expect(moduleFor("scenes/town.scene.ron", modules)).toBeUndefined();
});

test("build_events_are_checked_and_bad_messages_dropped", () => {
  expect(readBuildEvent({ topic: "build", event: "started", module: "build/hero.wasm" })).toEqual({
    event: "started",
    module: "build/hero.wasm",
  });
  const finished = readBuildEvent({
    topic: "build",
    event: "finished",
    module: "build/hero.wasm",
    ok: false,
    reloaded: false,
    error: "the build failed with 1 error(s)",
    diagnostics: [
      { path: "scripts/hero/src/lib.rs", line: 2, column: 5, severity: "error", message: "cannot find value" },
      { path: "x.rs", line: "2", column: 1, severity: "error", message: "bad line" },
      { path: "x.rs", line: 1, column: 1, severity: "note", message: "a note" },
    ],
  });
  expect(finished).toMatchObject({ event: "finished", ok: false, diagnostics: [{ line: 2, column: 5 }] });
  expect(readBuildEvent({ topic: "file", paths: [] })).toBeUndefined();
  expect(readBuildEvent({ topic: "build", event: "started" })).toBeUndefined();
});

test("the_summary_says_what_happened", () => {
  const base = { event: "finished" as const, module: "m", diagnostics: [] };
  const warn = { path: "a.rs", line: 1, column: 1, severity: "warning" as const, message: "w" };
  const err = { ...warn, severity: "error" as const };
  expect(buildSummary({ ...base, ok: true, reloaded: true })).toBe("Built and reloaded");
  expect(buildSummary({ ...base, ok: true, reloaded: true, diagnostics: [warn] })).toBe(
    "Built and reloaded (1 warning)",
  );
  expect(buildSummary({ ...base, ok: false, reloaded: false, diagnostics: [err, err, warn] })).toBe(
    "Build failed: 2 errors, 1 warning",
  );
  expect(buildSummary({ ...base, ok: false, reloaded: false, error: "couldn't run cargo" })).toBe(
    "Build failed: couldn't run cargo",
  );
  expect(buildSummary({ ...base, ok: true, reloaded: false, error: "not a component" })).toBe(
    "Built, but not reloaded: not a component",
  );
});

test("messages_land_on_their_line_and_column_even_past_the_end", () => {
  const doc = Text.of(["fn a() {", "    x", "}"]);
  expect(positionOf(doc, 2, 5)).toBe(13);
  expect(positionOf(doc, 2, 99)).toBe(14);
  expect(positionOf(doc, 9, 1)).toBe(doc.line(3).from);
  expect(positionOf(doc, 0, 0)).toBe(0);
});
