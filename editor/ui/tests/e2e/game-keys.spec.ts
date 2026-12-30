// Playing in the editor with a real keyboard (M23b): nothing here calls `input.inject` itself.
import type { Page } from "@playwright/test";

import { type Engine, expect, test } from "./engine";

test.use({ project: { example: "m23-test-room", scene: "scenes/test_room.scene.ron" } });

const actors = async (engine: Engine) => {
  const ask = { with: ["ai.Brain"], world: "play" };
  return (await engine.agent.call<{ rows: unknown[] }>("query.run", ask)).rows.length;
};

/** Plays and clicks in an empty corner of the picture. */
async function play(page: Page, engine: Engine) {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(page.getByRole("tree", { name: "Project files" })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "Play", exact: true }).click();
  await expect(page.getByText("Playing", { exact: true })).toBeVisible({ timeout: 30_000 });
  const box = await page.getByTestId("viewport").boundingBox();
  if (box === null) throw new Error("no picture");
  await page.mouse.click(box.x + box.width / 2, box.y + box.height - 20);
}

test("keys_pressed_after_a_click_in_the_picture_reach_the_game_until_escape", async ({ page, engine }) => {
  await play(page, engine);
  const label = page.getByText("Keys go to the game");
  await expect(label).toBeVisible();
  expect(await actors(engine)).toBe(0);
  await page.keyboard.press("2");
  await expect.poll(() => actors(engine)).toBe(1);
  // R clears the room, and does not also pick the editor's Scale tool.
  await page.keyboard.press("r");
  await expect.poll(() => actors(engine)).toBe(0);
  const scale = page.getByRole("button", { name: "Scale", exact: true });
  await expect(scale).toHaveAttribute("aria-pressed", "false");

  await page.keyboard.press("Escape");
  await expect(label).toBeHidden();
  await page.keyboard.press("2");
  await page.keyboard.press("r");
  await expect(scale).toHaveAttribute("aria-pressed", "true");
  expect(await actors(engine)).toBe(0);
});
