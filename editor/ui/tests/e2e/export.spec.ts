// File → Export… end to end (M19 19.9): the example game packages through the dialog with the
// real player, and its report names files that exist.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

import { expect, test } from "./engine";

/** A cold shader cache compiles every variant the game needs. */
const BUILD_MS = 600_000;

test("the_game_exports_through_the_file_menu", async ({ page, engine }) => {
  test.setTimeout(BUILD_MS + 60_000);
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const open = async () => {
    await page.getByRole("menuitem", { name: "File" }).click();
    await page.getByRole("menuitem", { name: "Export…" }).click();
    return page.getByRole("dialog", { name: "Export" });
  };
  let dialog = await open();
  await dialog.getByLabel("Output folder").fill("../outside");
  await expect(dialog.getByRole("status")).toContainText("inside the project");
  await expect(dialog.getByRole("button", { name: "Export" })).toBeDisabled();
  await dialog.getByLabel("Output folder").fill("dist");
  await dialog.getByRole("button", { name: "Export" }).click();
  await expect(dialog.getByRole("status")).toContainText("Building the game into dist");
  await page.screenshot({ path: "test-results/export-building.png" });

  // The build carries on with the dialog closed, and the next one opened picks it up.
  await dialog.getByRole("button", { name: "Hide" }).click();
  dialog = await open();
  await expect(dialog.getByRole("status")).toContainText("m1-physics-stack 0.1.0 is in dist/", { timeout: BUILD_MS });
  await expect(dialog.getByRole("row", { name: /^shaders/ })).toBeVisible();
  await page.screenshot({ path: "test-results/export-done.png" });
  const report = readFileSync(join(engine.dir, "dist/package-report.ron"), "utf8");
  const archive = /archive: "([^"]+)"/.exec(report)?.[1] ?? "";
  expect(existsSync(join(engine.dir, "dist", archive))).toBe(true);
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(dialog).toBeHidden();
});
