// Code tabs (ADR-0384; M18 18.19): which files open, the unsaved store, typing, and tab rules.
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { CodeDocuments } from "../../src/code/documents";
import { extensionOf, isCodeFile, LANGUAGES, languageOf } from "../../src/code/languages";
import { unsavedLabel } from "../../src/code/useCodeGuard";
import { isTyping } from "../../src/ui/typing";
import { closeTab, codePath, INITIAL, openTab, tabId } from "../../src/workspace/tabs";

test("text_files_open_in_code_tabs_and_others_do_not", () => {
  expect(extensionOf("scripts/hero/src/lib.rs")).toBe("rs");
  expect(extensionOf("Cargo.TOML")).toBe("toml");
  expect(extensionOf(".gitignore")).toBe("");
  expect(isCodeFile("scripts/hero/src/lib.rs")).toBe(true);
  expect(isCodeFile("scenes/town.scene.ron")).toBe(true);
  expect(isCodeFile("shaders/water.slang")).toBe(true);
  expect(isCodeFile("assets/rock.glb")).toBe(false);
  expect(isCodeFile(".concordia/state.ron")).toBe(false);
  expect(isCodeFile("scripts//lib.rs")).toBe(false);
  expect(isCodeFile("")).toBe(false);
  expect(languageOf("concordia.toml").name).toBe("TOML");
  expect(languageOf("notes.txt").name).toBe("Plain Text");
});

test("the_page_opens_exactly_the_text_files_the_engine_reads", () => {
  const rust = readFileSync(join(__dirname, "../../../../crates/concordia-api/src/methods/file.rs"), "utf8");
  const list = /TEXT_EXTENSIONS: \[&str; \d+\] = \[([^\]]*)\]/.exec(rust)?.[1];
  expect(list).toBeDefined();
  const engine = [...(list ?? "").matchAll(/"([a-z]+)"/g)].map((m) => m[1]).sort();
  expect(Object.keys(LANGUAGES).sort()).toEqual(engine);
});

test("languages_load_their_highlighting", async () => {
  for (const ext of ["rs", "toml", "json", "md"]) {
    const loaded = await LANGUAGES[ext]?.load?.();
    expect(loaded, ext).toBeDefined();
  }
});

test("the_documents_store_tracks_unsaved_tabs_and_saves_them_all", async () => {
  const docs = new CodeDocuments();
  const seen: number[] = [];
  docs.subscribe(() => seen.push(docs.unsaved().size));
  const saves: string[] = [];
  const actions = (path: string, ok: boolean) => ({
    save: async () => {
      saves.push(path);
      if (ok) docs.setDirty(path, false);
      return ok;
    },
    undo: () => undefined,
    redo: () => undefined,
    close: () => undefined,
  });
  const offA = docs.register("a.rs", actions("a.rs", true));
  docs.register("b.rs", actions("b.rs", false));
  docs.setDirty("a.rs", true);
  docs.setDirty("a.rs", true);
  docs.setDirty("b.rs", true);
  expect([...docs.unsaved()]).toEqual(["a.rs", "b.rs"]);
  expect(seen).toEqual([1, 2]);
  expect(await docs.saveAll()).toBe(false);
  expect(saves.sort()).toEqual(["a.rs", "b.rs"]);
  expect([...docs.unsaved()]).toEqual(["b.rs"]);
  offA();
  expect(docs.actionsFor("a.rs")).toBeUndefined();
  expect(docs.actionsFor("b.rs")).toBeDefined();
});

test("closing_a_tab_forgets_its_unsaved_mark", () => {
  const docs = new CodeDocuments();
  const off = docs.register("a.rs", {
    save: async () => true,
    undo: () => undefined,
    redo: () => undefined,
    close: () => undefined,
  });
  docs.setDirty("a.rs", true);
  off();
  expect(docs.unsaved().size).toBe(0);
});

test("the_unsaved_prompt_names_one_file_or_counts_them", () => {
  expect(unsavedLabel(new Set(["scripts/a/src/lib.rs"]))).toBe("lib.rs");
  expect(unsavedLabel(new Set(["a.rs", "b.rs", "c.rs"]))).toBe("3 files");
});

test("typing_in_fields_and_code_tabs_is_left_alone_by_shortcuts", () => {
  const at = (el: HTMLElement) => {
    document.body.append(el);
    const e = new KeyboardEvent("keydown", { key: "w", bubbles: true });
    let typing = false;
    window.addEventListener("keydown", (ev) => (typing = isTyping(ev)), { once: true });
    el.dispatchEvent(e);
    el.remove();
    return typing;
  };
  const code = document.createElement("div");
  code.className = "cm-editor";
  const content = document.createElement("div");
  code.append(content);
  expect(at(document.createElement("input"))).toBe(true);
  expect(at(document.createElement("textarea"))).toBe(true);
  expect(at(document.createElement("select"))).toBe(true);
  expect(at(code)).toBe(true);
  expect(at(document.createElement("button"))).toBe(false);
});

test("code_tabs_open_once_per_file_and_only_for_text_files", () => {
  const one = openTab(INITIAL, { kind: "code", path: "scripts/a/src/lib.rs" });
  expect(one.active).toBe("code:scripts/a/src/lib.rs");
  expect(openTab(one, { kind: "code", path: "scripts/a/src/lib.rs" }).tabs).toHaveLength(2);
  expect(openTab(INITIAL, { kind: "code", path: "assets/rock.glb" })).toBe(INITIAL);
  expect(codePath(tabId({ kind: "code", path: "a/b.ron" }))).toBe("a/b.ron");
  expect(codePath("graph:a.graph.ron")).toBeUndefined();
  expect(closeTab(one, "code:scripts/a/src/lib.rs").tabs).toHaveLength(1);
});
