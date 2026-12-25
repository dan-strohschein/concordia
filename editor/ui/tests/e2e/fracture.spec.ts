// Fracture in the editor end to end (M8 8.10c): a cube of the stack is fractured from the Fracture
// panel (one undo step that cuts the recipe and makes it breakable), and the Explode slider pushes
// its engine-drawn pieces apart in the viewport.
import { existsSync } from "node:fs";
import { join } from "node:path";

import { expect, test } from "./engine";

test.use({ sections: "[fracture]\n\n[destruction]\n" });

const RECIPE = "breakables/pyramid-0-0.breakable.ron";

test("fracture_a_cube_and_preview_the_explode_view", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(page.getByRole("img", { name: "Viewport" })).toBeVisible({ timeout: 20_000 });
  await page.getByRole("treeitem", { name: "Pyramid 0.0", exact: true }).click();
  const panel = page.getByRole("region", { name: "Fracture" });
  await expect(panel).toBeVisible();
  await panel.getByLabel("Cells").fill("8");
  await panel.getByRole("button", { name: "Fracture", exact: true }).click();
  await expect.poll(() => existsSync(join(engine.dir, RECIPE))).toBe(true);
  const cube = (await engine.idsByName())["Pyramid 0.0"];
  // The panel writes the recipe file first and makes the cube breakable after, so wait for both.
  const recipe = async () => {
    try {
      const breakable = await engine.agent.call<{ value: { recipe: string } }>("component.get", {
        entity: cube,
        component: "Breakable",
      });
      return breakable.value.recipe;
    } catch {
      return null;
    }
  };
  await expect.poll(recipe).toBe(RECIPE);
  const history = await engine.agent.call<{ entries: { actor: string; label: string }[] }>("txn.history", {});
  const fractures = history.entries.filter((e) => e.label === "fracture").map((e) => e.actor);
  expect(fractures).toEqual(["human:local"]);

  // The engine draws the pieces over the viewport; pushed apart, the picture changes.
  const { view } = await engine.agent.call<{ view: unknown }>("viewport.navigate", {});
  const shot = async () =>
    (
      await engine.agent.call<{ image: { data_base64: string } }>("capture.screenshot", {
        view,
        width: 320,
        height: 180,
        overlays: true,
      })
    ).image.data_base64;
  const plain = await shot();
  await panel.getByRole("checkbox", { name: "Pieces" }).check();
  await expect.poll(shot).not.toBe(plain);
  const together = await shot();
  await panel.getByLabel("Explode").fill("1.5");
  await expect.poll(shot).not.toBe(together);
  await expect(panel).toContainText("1.50");
});
