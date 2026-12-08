// File → Import… end to end (M18 18.30): the repo's Godot sample and Unreal sample bundle import
// through the dialog into the project (the folder typed, as in a browser there is no picker);
// a folder that isn't a project is refused with the engine's reason; Export is coming soon.
import { existsSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";

import { expect, test } from "./engine";

const repo = resolve(import.meta.dirname, "../../../..");

async function openImport(page: import("@playwright/test").Page, url: string) {
  await page.goto(`/?engine=${encodeURIComponent(url)}`);
  await page.getByRole("menuitem", { name: "File" }).click();
  await page.getByRole("menuitem", { name: "Import…" }).click();
  return page.getByRole("dialog", { name: "Import" });
}

test("a_godot_project_imports_through_the_file_menu", async ({ page, engine }) => {
  const dialog = await openImport(page, engine.url);
  await expect(dialog.getByRole("radio", { name: /Unity/ })).toBeDisabled();
  await dialog.getByLabel("Source folder").fill(join(repo, "examples/godot-sample"));
  await expect(dialog.getByLabel("Destination folder")).toHaveValue("imported/godot-sample");
  await expect(dialog.getByRole("status")).toContainText("Will import", { timeout: 60_000 });
  await page.screenshot({ path: "test-results/import-godot-scan.png" });
  await dialog.getByRole("button", { name: "Import" }).click();
  await expect(dialog.getByRole("status")).toContainText("files written", { timeout: 60_000 });
  await page.screenshot({ path: "test-results/import-godot-done.png" });
  const dest = join(engine.dir, "imported/godot-sample");
  expect(existsSync(join(dest, "import-report.ron"))).toBe(true);
  expect(readdirSync(dest, { recursive: true }).some((f) => String(f).endsWith(".scene.ron"))).toBe(true);

  // One undo takes the whole import back.
  await dialog.getByRole("button", { name: "Done" }).click();
  await page.getByRole("menuitem", { name: "Edit", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Undo/ }).click();
  await expect.poll(() => existsSync(join(dest, "import-report.ron")), { timeout: 20_000 }).toBe(false);
});

test("an_unreal_bundle_imports_and_a_wrong_folder_is_refused", async ({ page, engine }) => {
  const dialog = await openImport(page, engine.url);
  await dialog.getByRole("radio", { name: /Unreal/ }).click();
  await dialog.getByLabel("Source folder").fill(join(repo, "examples/godot-sample"));
  await expect(dialog.getByRole("status")).toHaveAttribute("data-state", "error", { timeout: 60_000 });
  await expect(dialog.getByRole("status")).toContainText("This folder has no bundle.json");
  await expect(dialog.getByRole("button", { name: "Import" })).toBeDisabled();
  await page.screenshot({ path: "test-results/import-unreal-refused.png" });

  await dialog.getByLabel("Source folder").fill(join(repo, "tests/fixtures/unreal/sample.ixbundle"));
  await expect(dialog.getByLabel("Destination folder")).toHaveValue("imported/sample");
  await expect(dialog.getByRole("status")).toContainText("Will import", { timeout: 60_000 });
  await dialog.getByRole("button", { name: "Import" }).click();
  await expect(dialog.getByRole("status")).toContainText("files written", { timeout: 60_000 });
  expect(existsSync(join(engine.dir, "imported/sample/import-report.ron"))).toBe(true);
});

test("export_is_coming_soon", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await page.getByRole("menuitem", { name: "File" }).click();
  await page.getByRole("menuitem", { name: "Export…" }).click();
  const dialog = page.getByRole("dialog", { name: "Export" });
  await expect(dialog).toContainText("Coming soon");
  await page.screenshot({ path: "test-results/export-soon.png" });
  await dialog.getByRole("button", { name: "OK" }).click();
  await expect(dialog).toBeHidden();
});
