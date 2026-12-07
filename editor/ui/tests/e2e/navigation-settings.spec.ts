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

// ADR-0383 (18.16): a trackpad swipe pans and a pinch (Ctrl + wheel in a browser) zooms the scene,
// never the page.
test("a_trackpad_swipe_and_a_pinch_move_the_camera_not_the_page", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const image = page.getByRole("img", { name: "Viewport" });
  await expect(image).toBeVisible({ timeout: 20_000 });
  const box = await page.getByTestId("viewport").boundingBox();
  if (box === null) throw new Error("no viewport");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const before = await image.getAttribute("src");

  await page.mouse.wheel(40, 0);
  await expect(image).not.toHaveAttribute("src", before ?? "", { timeout: 15_000 });
  const panned = await image.getAttribute("src");

  await page.keyboard.down("Control");
  await page.mouse.wheel(0, -30);
  await page.keyboard.up("Control");
  await expect(image).not.toHaveAttribute("src", panned ?? "", { timeout: 15_000 });
  expect(await page.evaluate(() => window.visualViewport?.scale ?? 1)).toBe(1);
});

// ADR-0383 (18.17): holding the right button looks around; W flies forward instead of picking the
// Move tool.
test("right_drag_looks_and_w_flies_without_changing_the_tool", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const image = page.getByRole("img", { name: "Viewport" });
  await expect(image).toBeVisible({ timeout: 20_000 });
  const box = await page.getByTestId("viewport").boundingBox();
  if (box === null) throw new Error("no viewport");
  const [cx, cy] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(cx, cy);
  const before = await image.getAttribute("src");

  await page.mouse.down({ button: "right" });
  await page.mouse.move(cx + 40, cy, { steps: 4 });
  await expect(image).not.toHaveAttribute("src", before ?? "", { timeout: 15_000 });
  const looked = await image.getAttribute("src");
  await page.keyboard.down("w");
  await expect(image).not.toHaveAttribute("src", looked ?? "", { timeout: 15_000 });
  await page.keyboard.up("w");
  await page.mouse.up({ button: "right" });

  await expect(page.getByRole("button", { name: /^Select/ })).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByRole("button", { name: /^Move/ })).toHaveAttribute("aria-pressed", "false");
});
