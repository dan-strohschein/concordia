// The Animation Blueprint editor end to end (M20 20.12, ADR-0422): a graph an agent wrote opens
// from the FileSystem in its own tab; the viewport plays it; the palette, Details, My Blueprint and
// Tidy each write the .animgraph.ron through `animgraph.apply`.
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

import { expect, REPO, test } from "./engine";

test.use({ project: { example: "m12-rig", scene: "scenes/mannequin.scene.ron" } });

const GRAPH = "assets/anim/hero.animgraph.ron";
const MODEL = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb";

test("an_animation_blueprint_opens_previews_and_edits", async ({ page, engine }) => {
  const shots = join(REPO, "target/m20/20.12");
  mkdirSync(shots, { recursive: true });
  await engine.agent.call("animgraph.apply", {
    path: GRAPH,
    actor: "agent:test#1",
    edits: [
      { AddParameter: { name: "speed", value: { Float: 0.5 } } },
      { AddNode: { name: "idle", node: { Clip: { clip: `${MODEL}#clip/idle` } } } },
      { AddNode: { name: "walk", node: { Clip: { clip: `${MODEL}#clip/walk` } } } },
      { AddNode: { name: "move", node: { Blend2: { a: "idle", b: "walk", amount: "speed" } } } },
      { SetRoot: { name: "move" } },
    ],
  });
  const file = join(engine.dir, GRAPH);

  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("hero.animgraph.ron")).toBeVisible({ timeout: 30_000 });
  await files.getByText("hero.animgraph.ron").dblclick();
  await expect(page.getByRole("tab", { name: "hero", selected: true })).toBeVisible();
  const editor = page.getByLabel(`Animation Blueprint: ${GRAPH}`);
  await expect(editor.getByRole("status", { name: "Compile status" })).toHaveText("Compiled", { timeout: 30_000 });
  await expect(editor.getByTestId("anim-card-move")).toContainText("Blend");
  await expect(editor.getByTestId("anim-card-idle")).toContainText("Sequence Player");
  await expect(editor.getByRole("img", { name: "Animation Blueprint viewport" }).locator("img")).toBeVisible({
    timeout: 60_000,
  });
  await page.screenshot({ path: join(shots, "blueprint.png") });

  // A palette click adds a Blend Multi with no inputs: the engine refuses to compile it and says why.
  await editor.getByRole("listbox", { name: "Anim nodes" }).getByText("Blend Multi").click();
  await expect.poll(() => readFileSync(file, "utf8")).toContain("BlendN");
  await expect(editor.getByRole("status", { name: "Compile status" })).toHaveText("Compile errors");
  await editor.getByRole("button", { name: "Compile" }).click();
  await expect(editor.getByRole("dialog", { name: "Compiler Results" })).toContainText("blend_multi");
  await page.screenshot({ path: join(shots, "compiler-results.png") });
  await editor.getByRole("button", { name: "Compile" }).click();

  // Details: rename the blend; the root follows.
  await editor.getByTestId("anim-card-move").click();
  const name = editor.getByLabel("Node move").getByLabel("Node Name");
  await name.fill("locomotion");
  await name.press("Tab");
  await expect.poll(() => readFileSync(file, "utf8")).toContain('root: "locomotion"');
  await expect(editor.getByLabel("Node locomotion")).toBeVisible();
  await page.screenshot({ path: join(shots, "details.png") });

  // My Blueprint: a new Bool variable, then Tidy lays every card out.
  await editor.getByRole("button", { name: "Add Variable" }).click();
  await page.getByRole("menuitem", { name: "Bool" }).click();
  await expect.poll(() => readFileSync(file, "utf8")).toContain("new_bool");
  await expect(editor.getByRole("listbox", { name: "Variables" })).toContainText("new_bool");
  const before = readFileSync(file, "utf8");
  await editor.getByRole("button", { name: "Tidy" }).click();
  await expect.poll(() => readFileSync(file, "utf8")).not.toBe(before);
  await page.waitForTimeout(500); // the view's fit animation
  await page.screenshot({ path: join(shots, "tidied.png") });
});
