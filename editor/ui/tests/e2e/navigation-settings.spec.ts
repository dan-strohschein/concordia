// Editor settings and viewport controls end to end (ADR-0383; M18 18.15): Editor → Settings…
// changes the zoom sensitivity and keeps it; Help → Viewport Controls names the moves.
import type { Page } from "@playwright/test";

import { expect, test } from "./engine";

async function menu(page: Page, title: string, item: RegExp) {
  await page.getByRole("menubar").getByRole("menuitem", { name: title, exact: true }).click();
  await page.getByRole("menu", { name: title }).getByRole("menuitem", { name: item }).click();
}

test("editor_settings_keep_the_zoom_sensitivity_and_help_lists_the_controls", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(page.getByRole("img", { name: "Viewport" })).toBeVisible({ timeout: 20_000 });

  await menu(page, "Editor", /^Settings…$/);
  const settings = page.getByRole("dialog", { name: "Editor Settings" });
  await settings.getByRole("slider", { name: "Zoom sensitivity" }).fill("0.3");
  await expect(settings).toContainText("0.3×");
  await settings.getByRole("button", { name: "Done" }).click();
  await expect(settings).toBeHidden();

  // Kept per user (the unit tests cover reading it back at start-up).
  const stored = await page.evaluate(() => localStorage.getItem("concordia.navigation"));
  expect(JSON.parse(stored ?? "{}")).toMatchObject({ zoomSensitivity: 0.3 });
  await menu(page, "Editor", /^Settings…$/);
  await expect(page.getByRole("slider", { name: "Zoom sensitivity" })).toHaveValue("0.3");
  await page.getByRole("dialog", { name: "Editor Settings" }).getByRole("button", { name: "Done" }).click();

  await menu(page, "Help", /Viewport Controls/);
  const help = page.getByRole("dialog", { name: "Viewport Controls" });
  await expect(help).toContainText("Middle-drag");
  await expect(help).toContainText("Alt + left-drag");
});
