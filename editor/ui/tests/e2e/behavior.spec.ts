// A brain's tab end to end (M23b 23b.1): each of the test room's brains opens from the FileSystem
// with every step on a card; a converted one takes an agent's names live and opens as a graph too.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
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

type Graph = {
  nodes: Record<string, { op: string; inputs: Record<string, unknown> }>;
  exec: [string, string, string, string][];
  labels?: Record<string, unknown>;
};

/** A brain without its random ids: each node by its place in the order steps are tried. */
async function meaning(engine: Engine, path: string) {
  const { graph, order } = await engine.agent.call<{ graph: Graph; order: string[] }>("ai.brain_read", { path });
  const root = Object.keys(graph.nodes).find((id) => graph.nodes[id]?.op === "behavior.root") ?? "";
  const name = new Map([root, ...order].map((id, i) => [id, `n${i}`]));
  const of = (id: string) => name.get(id) ?? id;
  return {
    nodes: Object.fromEntries(Object.entries(graph.nodes).map(([id, n]) => [of(id), n])),
    exec: graph.exec.map(([a, pin, b, to]) => [of(a), pin, of(b), to].join(" ")).sort(),
    labels: Object.fromEntries(Object.entries(graph.labels ?? {}).map(([id, l]) => [of(id), l])),
  };
}

test("a_brain_is_built_from_nothing_undone_and_redone", async ({ page, engine }) => {
  const shots = join(REPO, "target/m23/23b.2");
  mkdirSync(shots, { recursive: true });
  await openEditor(page, engine);
  const path = "ai/kit.graph.ron";
  await page.getByRole("menuitem", { name: "File", exact: true }).click();
  await page.getByRole("menuitem", { name: "New Behavior…" }).click();
  const ask = page.getByRole("dialog", { name: "New Behavior" });
  await ask.getByRole("textbox").fill(path);
  await ask.getByRole("button", { name: "Create" }).click();
  const brain = panel(page, path);
  await expect(brain.getByText("Nothing here yet.")).toBeVisible();
  await expect(files(page).getByText("kit.graph.ron")).toBeVisible();
  const empty = await meaning(engine, path);

  const steps = brain.getByRole("group", { name: "Steps" });
  const add = (name: string) => steps.getByRole("button", { name, exact: true }).click();
  const card = (title: string) => brain.locator(".cn-brain-card").filter({ hasText: title });
  const say = (text: string) => expect(brain.getByText(text, { exact: true })).toBeVisible();
  await add("Selector");
  await say("1 problem");
  await add("Wait");
  await say("2 steps, no problems");
  await add("Sequence");
  await add("Dodge");
  // The sequence was picked when it was added, so the dodge went under it.
  await say("4 steps, no problems");
  await expect(card("Get out of danger")).toBeInViewport({ ratio: 1 });
  await card("Get out of danger").click();
  const details = brain.getByRole("complementary", { name: "Step details" });
  await steps.getByRole("button", { name: "Cooldown", exact: true }).click();
  await say("5 steps, no problems");
  const seconds = details.getByLabel("Seconds");
  await seconds.fill("2.5");
  await seconds.press("Enter");
  await expect(card("Get out of danger")).toContainText("rests 2.5 s afterwards");
  await card("Wait 1 s").click();
  await details.getByLabel("Name of Wait 1 s").fill("Catch its breath");
  await details.getByLabel("Name of Wait 1 s").press("Enter");
  await expect(card("Catch its breath")).toBeVisible();
  // Dragged above the wait, the sequence is tried first.
  const [from, to] = [await card("Do each in order").boundingBox(), await card("Catch its breath").boundingBox()];
  if (from === null || to === null) throw new Error("cards not on screen");
  await page.mouse.move(from.x + 60, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + 60, to.y - 4, { steps: 12 });
  await expect(brain.locator(".cn-brain-mark")).toBeVisible();
  await page.screenshot({ path: join(shots, "dragging.png") });
  await page.mouse.up();
  await expect(card("Do each in order").locator(".cn-brain-title i")).toHaveText("1");
  await expect(card("Catch its breath").locator(".cn-brain-title i")).toHaveText("4");
  await page.screenshot({ path: join(shots, "built.png") });
  const built = await meaning(engine, path);

  // The same brain made through the API is the same file, but for its ids.
  const id = (n: number) => `01900000-0000-7000-8000-00000000000${n}`;
  const node = (n: number, op: string) => ({ AddNode: { id: id(n), op: `behavior.${op}`, at: null } });
  const link = (a: number, from_pin: string, b: number) => ({
    ConnectExec: { from: id(a), from_pin, to: id(b), to_pin: "in" },
  });
  const secs = (n: number, Float: number) => ({ SetValue: { node: id(n), pin: "seconds", value: { Float } } });
  await engine.agent.call("graph.apply", {
    path: "ai/same.graph.ron",
    kind: "Behavior",
    actor: "agent:test#1",
    edits: [
      ...["root", "selector", "sequence", "cooldown", "dodge", "wait"].map((op, n) => node(n, op)),
      secs(3, 2.5),
      secs(5, 1),
      { SetLabel: { node: id(5), name: "Catch its breath", note: "" } },
      link(0, "child", 1),
      link(1, "child0", 2),
      link(1, "child1", 5),
      link(2, "child0", 3),
      link(3, "child", 4),
    ],
  });
  expect(built).toEqual(await meaning(engine, "ai/same.graph.ron"));
  await engine.agent.call("txn.undo", { actor: "agent:test#1" });

  // Eight gestures (five steps, a value, a name, a drag) are eight undo steps.
  await brain.locator(".react-flow__pane").click({ position: { x: 20, y: 300 } });
  for (let i = 0; i < 8; i++) await page.keyboard.press("ControlOrMeta+z");
  await expect(brain.getByText("Nothing here yet.")).toBeVisible();
  expect(await meaning(engine, path)).toEqual(empty);
  for (let i = 0; i < 8; i++) await page.keyboard.press("ControlOrMeta+Shift+z");
  await expect(card("Catch its breath").locator(".cn-brain-title i")).toHaveText("4");
  expect(await meaning(engine, path)).toEqual(built);
});

test("a_changed_brain_is_applied_and_a_recording_is_asked_about", async ({ page, engine }) => {
  const shots = join(REPO, "target/m23/23b.2");
  mkdirSync(shots, { recursive: true });
  await openEditor(page, engine);
  const path = "ai/grazer.bt.ron";
  await files(page).getByText("grazer.bt.ron").dblclick();
  const brain = panel(page, path);
  await expect(brain.getByText("Wander 8 m")).toBeVisible();
  await expect(brain.getByRole("button", { name: "Apply" })).toBeDisabled();
  await engine.agent.call("sim.step", { ticks: 5 });
  await expect(brain.getByRole("button", { name: "Applied" })).toBeDisabled();

  const file = join(engine.dir, path);
  const radius = (from: string, to: string) => {
    const before = readFileSync(file, "utf8");
    const after = before.replace(`radius: ${from}`, `radius: ${to}`);
    expect(after).not.toBe(before);
    writeFileSync(file, after);
  };
  radius("8.0", "6.0");
  await engine.agent.call("sim.step", { ticks: 1 });
  await expect(brain.getByText("Wander 6 m")).toBeVisible();
  await brain.getByRole("button", { name: "Apply", exact: true }).click();
  await expect(brain.getByRole("button", { name: "Applied" })).toBeVisible();

  await engine.agent.call("sim.stop");
  await engine.agent.call("replay.record", { action: "start", path: "tests/replays/goat.replay.ron" });
  await engine.agent.call("sim.step", { ticks: 5 });
  radius("6.0", "7.0");
  await engine.agent.call("sim.step", { ticks: 1 });
  await brain.getByRole("button", { name: "Apply", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Play is being recorded" });
  await expect(dialog).toBeVisible();
  await page.screenshot({ path: join(shots, "recording.png") });
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(brain.getByRole("button", { name: "Apply", exact: true })).toBeEnabled();
  await brain.getByRole("button", { name: "Apply", exact: true }).click();
  await dialog.getByRole("button", { name: "Apply and restart" }).click();
  await expect(brain.getByText(/saved as tests\/replays\/goat.replay.ron/)).toBeVisible();
  await expect(brain.getByRole("button", { name: "Applied" })).toBeVisible();
  const stopped = await engine.agent.call<{ path: string }>("replay.record", { action: "stop" });
  expect(stopped.path).toBe("tests/replays/goat-2.replay.ron");
});
