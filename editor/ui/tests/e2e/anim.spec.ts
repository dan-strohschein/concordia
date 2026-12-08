// The Animation Sequence editor end to end (M20 20.4, ADR-0420): a model's clip opens from the
// FileSystem in its own tab with a rendered viewport and the read-only banner; the transport plays,
// pauses, steps and loops; Create Editable Copy writes a .clip.ron and opens it.
import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";

import { expect, REPO, test } from "./engine";

test.use({ project: { example: "m12-rig", scene: "scenes/mannequin.scene.ron" } });

const SHOTS = join(REPO, "target/m20/20.4");

test("a_models_clip_opens_plays_steps_and_copies", async ({ page, engine }) => {
  mkdirSync(SHOTS, { recursive: true });
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  const caret = files.getByRole("button", { name: "Show mannequin.glb's animations" });
  await expect(caret).toBeVisible({ timeout: 30_000 });
  await caret.click();
  await files.getByText("walk", { exact: true }).dblclick();
  await expect(page.getByRole("tab", { name: "walk", selected: true })).toBeVisible();
  await expect(page.getByRole("note")).toContainText("walk is imported from assets/characters/mannequin.glb");

  const picture = page.getByRole("img", { name: "Animation viewport" }).locator("img");
  await expect(picture).toBeVisible({ timeout: 60_000 });
  const frame = page.getByLabel("Frame", { exact: true });
  await expect(frame).toHaveText("0 / 48");
  await page.screenshot({ path: join(SHOTS, "imported-walk.png") });

  const transport = page.getByRole("toolbar", { name: "Transport" });
  const first = await picture.getAttribute("src");
  await transport.getByRole("button", { name: "Play Forward" }).click();
  await expect
    .poll(async () => Number((await frame.textContent())?.split(" ")[0]), { timeout: 10_000 })
    .toBeGreaterThan(2);
  await expect.poll(() => picture.getAttribute("src"), { timeout: 20_000 }).not.toBe(first);
  await transport.getByRole("button", { name: "Pause" }).click();
  await transport.getByRole("button", { name: "To Front" }).click();
  await expect(frame).toHaveText("0 / 48");
  await transport.getByRole("button", { name: "Step Forward" }).click();
  await transport.getByRole("button", { name: "Step Forward" }).click();
  await expect(frame).toHaveText("2 / 48");
  const loop = transport.getByRole("button", { name: "Loop" });
  await expect(loop).toHaveAttribute("aria-pressed", "true");
  await loop.click();
  await expect(loop).toHaveAttribute("aria-pressed", "false");
  await transport.getByRole("button", { name: "Step Back" }).click();
  await expect(frame).toHaveText("1 / 48");
  await page.screenshot({ path: join(SHOTS, "stepped.png") });

  await page.getByRole("note").getByRole("button", { name: "Create Editable Copy" }).click();
  await expect(page.getByRole("tab", { name: "walk", selected: true })).toHaveCount(1);
  await expect.poll(() => existsSync(join(engine.dir, "assets/characters/walk.clip.ron"))).toBe(true);
  await expect(page.getByRole("note")).toHaveCount(0, { timeout: 10_000 });
  await expect(page.getByLabel("Animation: assets/characters/walk.clip.ron")).toBeVisible();
  await expect(page.getByRole("img", { name: "Animation viewport" }).last().locator("img")).toBeVisible({
    timeout: 60_000,
  });
  await page.screenshot({ path: join(SHOTS, "editable-copy.png") });
});
