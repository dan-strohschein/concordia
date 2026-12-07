// Code tabs end to end (ADR-0384; M18 18.19): a project text file opens from the FileSystem dock in
// its own tab, typing marks it unsaved, ⌘Z undoes the typing (not the engine's history), ⌘S saves
// it through the engine, and closing an unsaved tab asks first.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import type { Page } from "@playwright/test";

import { expect, test, type Engine } from "./engine";

const PATH = "scripts/hero/src/lib.rs";
const TEXT = "// The hero.\nfn speed() -> f32 {\n    4.0\n}\n";
const mod = process.platform === "darwin" ? "Meta" : "Control";

function seed(engine: Engine) {
  mkdirSync(join(engine.dir, "scripts/hero/src"), { recursive: true });
  writeFileSync(join(engine.dir, PATH), TEXT);
}

const disk = (engine: Engine) => readFileSync(join(engine.dir, PATH), "utf8");

async function openScript(page: Page, engine: Engine) {
  seed(engine);
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("lib.rs", { exact: true })).toBeVisible({ timeout: 20_000 });
  await files.getByText("lib.rs", { exact: true }).dblclick();
  await expect(page.getByRole("tab", { name: "lib.rs", selected: true })).toBeVisible();
  const code = page.getByLabel(`Code: ${PATH}`).locator(".cm-content");
  await expect(code).toContainText("fn speed()");
  return code;
}

test("a_script_opens_in_a_code_tab_highlighted_and_saves_with_cmd_s", async ({ page, engine }) => {
  const code = await openScript(page, engine);
  // Rust highlighting: `fn` is a keyword span, not plain text.
  await expect(code.locator("span", { hasText: /^fn$/ }).first()).toBeVisible();
  await expect(page.getByLabel("Code status")).toContainText("Rust");

  await code.click();
  await page.keyboard.press(`${mod}+End`);
  await page.keyboard.type("// faster\n");
  await expect(page.getByRole("button", { name: "Close lib.rs (unsaved)" })).toBeAttached();

  await page.keyboard.press(`${mod}+s`);
  await expect(page.getByRole("button", { name: "Close lib.rs", exact: true })).toBeAttached();
  expect(disk(engine)).toBe(`${TEXT}// faster\n`);
});

test("cmd_z_undoes_the_typing_and_leaves_the_scene_alone", async ({ page, engine }) => {
  const code = await openScript(page, engine);
  await code.click();
  await page.keyboard.press(`${mod}+End`);
  await page.keyboard.type("x");
  await page.keyboard.press(`${mod}+z`);
  await expect(code).not.toContainText("}x");
  await expect(page.getByRole("button", { name: "Close lib.rs", exact: true })).toBeAttached();
  // The engine's history was never touched: nothing to undo there.
  const undone = await engine.agent.call("txn.undo", { actor: "agent:test" }).catch((e: unknown) => String(e));
  expect(String(undone)).toMatch(/NothingToUndo|nothing to undo/i);
  expect(disk(engine)).toBe(TEXT);
});

test("closing_an_unsaved_code_tab_asks_and_can_save", async ({ page, engine }) => {
  const code = await openScript(page, engine);
  await code.click();
  await page.keyboard.press(`${mod}+End`);
  await page.keyboard.type("// kept\n");
  await page.getByRole("button", { name: "Close lib.rs (unsaved)" }).click();
  const ask = page.getByRole("dialog", { name: "Unsaved changes" });
  await expect(ask).toContainText("lib.rs");
  await ask.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("tab", { name: "lib.rs" })).toHaveCount(0);
  expect(disk(engine)).toBe(`${TEXT}// kept\n`);
});

test("saving_over_a_file_changed_on_disk_asks_first", async ({ page, engine }) => {
  const code = await openScript(page, engine);
  writeFileSync(join(engine.dir, PATH), "// an agent's version\n");
  await code.click();
  await page.keyboard.type("// mine\n");
  await page.keyboard.press(`${mod}+s`);
  const banner = page.getByRole("alert").filter({ hasText: "changed on disk" });
  await expect(banner).toBeVisible();
  expect(disk(engine)).toBe("// an agent's version\n");
  await banner.getByRole("button", { name: "Overwrite" }).click();
  await expect(banner).toHaveCount(0);
  expect(disk(engine)).toContain("// mine");
});

test("long_lines_scroll_inside_the_code_tab_and_never_push_the_docks", async ({ page, engine }) => {
  seed(engine);
  writeFileSync(join(engine.dir, PATH), `fn wide() { ${"let x = 1; ".repeat(60)}}\n`);
  await page.setViewportSize({ width: 1500, height: 900 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await page.getByRole("tree", { name: "Project files" }).getByText("lib.rs", { exact: true }).dblclick();
  await expect(page.getByLabel(`Code: ${PATH}`).locator(".cm-content")).toContainText("fn wide()");
  const panel = await page.getByRole("region", { name: "Code panel" }).boundingBox();
  const inspector = await page.getByRole("region", { name: "Inspector dock" }).boundingBox();
  expect((panel?.x ?? 0) + (panel?.width ?? 0)).toBeLessThanOrEqual((inspector?.x ?? 0) + 0.5);
});
