// Code tabs and the disk (ADR-0384; M18 18.21): reload, ask or ignore; and the code settings.
import { codeExtensions, DEFAULT_CODE, loadCode, saveCode } from "../../src/code/codeSettings";
import { onDiskChange } from "../../src/code/sync";
import { CODE_KEYS } from "../../src/shell/CodeKeys";

test("a_change_on_disk_reloads_a_clean_tab_asks_a_dirty_one_and_ignores_its_own_save", () => {
  expect(onDiskChange("v1", "v2", false)).toBe("reload");
  expect(onDiskChange("v1", "v2", true)).toBe("ask");
  expect(onDiskChange("v2", "v2", true)).toBe("ignore");
  expect(onDiskChange("v2", "v2", false)).toBe("ignore");
  expect(onDiskChange(undefined, "v1", false)).toBe("reload");
});

class Memory {
  items = new Map<string, string>();
  getItem = (k: string) => this.items.get(k) ?? null;
  setItem = (k: string, v: string) => void this.items.set(k, v);
}

test("code_settings_are_kept_per_user_and_fall_back_to_the_defaults", () => {
  const store = new Memory();
  expect(loadCode(store)).toEqual(DEFAULT_CODE);
  const mine = { fontSize: 16, tabSize: 2, insertSpaces: false, wordWrap: true, showWhitespace: true };
  saveCode(store, mine);
  expect(loadCode(store)).toEqual(mine);
  store.setItem("concordia.code", JSON.stringify({ fontSize: 99, tabSize: 3, wordWrap: "yes" }));
  expect(loadCode(store)).toEqual(DEFAULT_CODE);
  store.setItem("concordia.code", "{not json");
  expect(loadCode(store)).toEqual(DEFAULT_CODE);
  expect(() => saveCode(store, { ...mine, fontSize: 4 })).toThrow(RangeError);
  expect(() => saveCode(store, { ...mine, tabSize: 3 })).toThrow(RangeError);
});

test("every_code_setting_becomes_an_editor_extension", () => {
  const flat = (x: unknown): unknown[] => (Array.isArray(x) ? x.flatMap(flat) : [x]);
  const plain = flat(codeExtensions(DEFAULT_CODE)).length;
  const all = flat(codeExtensions({ ...DEFAULT_CODE, wordWrap: true, showWhitespace: true })).length;
  expect(all).toBe(plain + 2);
});

test("the_code_keys_list_saving_undo_and_finding", () => {
  const names = CODE_KEYS.map(([what]) => what);
  for (const want of ["Save", "Undo / Redo", "Close", "Find / Replace", "Go to line"]) expect(names).toContain(want);
});
