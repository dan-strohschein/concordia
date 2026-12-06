// The e2e engines share one DDC (compiled shaders, bakes) across tests, so only the first test of a
// run pays the cold shader compile (about 17 s of a 21 s first frame, measured 2026-12-06).
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { mergeDdc } from "../e2e/ddc";

const KEY_A = "a".repeat(64);
const KEY_B = "b".repeat(64);

function entry(root: string, key: string, text: string) {
  mkdirSync(join(root, key.slice(0, 2)), { recursive: true });
  writeFileSync(join(root, key.slice(0, 2), key), text);
}

test("merging_copies_new_entries_and_keeps_existing_ones", () => {
  const from = mkdtempSync(join(tmpdir(), "ddc-from-"));
  const to = join(mkdtempSync(join(tmpdir(), "ddc-to-")), "shared");
  entry(from, KEY_A, "new a");
  entry(from, KEY_B, "new b");
  entry(to, KEY_A, "old a");
  mergeDdc(from, to);
  expect(readFileSync(join(to, "aa", KEY_A), "utf8")).toBe("old a");
  expect(readFileSync(join(to, "bb", KEY_B), "utf8")).toBe("new b");
  expect(readdirSync(join(to, "bb"))).toEqual([KEY_B]);
});

test("merging_skips_anything_that_is_not_a_finished_entry", () => {
  const from = mkdtempSync(join(tmpdir(), "ddc-from-"));
  const to = mkdtempSync(join(tmpdir(), "ddc-to-"));
  entry(from, KEY_A, "a");
  writeFileSync(join(from, "aa", `${KEY_A}.tmp123`), "half written");
  writeFileSync(join(from, "notes.txt"), "x");
  mergeDdc(from, to);
  expect(readdirSync(join(to, "aa"))).toEqual([KEY_A]);
  expect(existsSync(join(to, "notes.txt"))).toBe(false);
});

test("merging_from_a_missing_folder_does_nothing", () => {
  const to = mkdtempSync(join(tmpdir(), "ddc-to-"));
  expect(() => mergeDdc(join(to, "absent"), to)).not.toThrow();
  expect(readdirSync(to)).toEqual([]);
});
