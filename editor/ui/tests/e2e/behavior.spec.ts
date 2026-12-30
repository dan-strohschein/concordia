// A brain's tab end to end (M23b 23b.1): each of the test room's brains opens from the FileSystem
// with every step on a card; a converted one takes an agent's names live and opens as a graph too.
import { mkdirSync } from "node:fs";
import { join } from "node:path";

import type { Page } from "@playwright/test";

import { type Engine, expect, REPO, test } from "./engine";

test.use({ project: { example: "m23-test-room", scene: "scenes/test_room.scene.ron" } });

interface Reading {
  order: string[];
  graph: { nodes: Record<string, { op: string }> };
}

const files = (page: Page) => page.getByRole("tree", { name: "Project files" });
const panel = (page: Page, path: string) => page.getByRole("group", { name: `Behavior: ${path}` });

async function openEditor(page: Page, engine: Engine) {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(files(page).getByText("grazer.bt.ron")).toBeVisible({ timeout: 30_000 });
}

test("every_brain_opens_with_every_step", async ({ page, engine }) => {
  const shots = join(REPO, "target/m23/23b.1");
  mkdirSync(shots, { recursive: true });
  await openEditor(page, engine);
  for (const name of ["skirmisher", "shooter", "caller", "protector", "grazer"]) {
    const path = `ai/${name}.bt.ron`;
    await files(page).getByText(`${name}.bt.ron`).dblclick();
    await expect(page.getByRole("tab", { name, selected: true })).toBeVisible();
    const { order } = await engine.agent.call<Reading>("ai.brain_read", { path });
    const brain = panel(page, path);
    await expect(brain.getByText(`${order.length} steps, no problems`)).toBeVisible();
    const numbers = await brain.locator(".cn-brain-card i").allTextContents();
    expect(numbers.map(Number).sort((a, b) => a - b)).toEqual(order.map((_, i) => i));
    await page.screenshot({ path: join(shots, `${name}.png`) });
  }
  const goat = panel(page, "ai/grazer.bt.ron");
  await goat.getByText("Wander 8 m").click();
  await expect(goat.getByRole("complementary", { name: "Step details" })).toContainText("Radius");
  await page.screenshot({ path: join(shots, "details.png") });
});

test("a_converted_brain_takes_an_agents_names_live", async ({ page, engine }) => {
  await engine.agent.call("ai.convert", { path: "ai/grazer.bt.ron" });
  const path = "ai/grazer.graph.ron";
  await openEditor(page, engine);
  await files(page).getByText("grazer.graph.ron").dblclick();
  const brain = panel(page, path);
  await expect(brain.getByText("Wander 8 m")).toBeVisible();
  const { graph } = await engine.agent.call<Reading>("ai.brain_read", { path });
  const wander = Object.keys(graph.nodes).find((id) => graph.nodes[id]?.op === "behavior.wander");
  await engine.agent.call("graph.apply", {
    path,
    actor: "agent:test#1",
    edits: [{ SetLabel: { node: wander, name: "Potter about", note: "Grass is here." } }],
  });
  await expect(brain.getByText("Potter about")).toBeVisible();
  await brain.getByRole("button", { name: "Edit as graph" }).click();
  await expect(page.getByLabel("Graph panel")).toBeVisible();
});
