// Watching an actor think, end to end (M23b 23b.4): the test room plays, the lit branch is what
// `ai.history` says, stepping back shows the moment before, and a click on an actor leads to its brain.
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

import type { Locator, Page } from "@playwright/test";

import { type History, settled } from "../../src/behavior/watch";
import { type Engine, expect, REPO, test } from "./engine";

test.use({ project: { example: "m23-test-room", scene: "scenes/test_room.scene.ron" } });

const shots = join(REPO, "target/m23/23b.4");
mkdirSync(shots, { recursive: true });
const shot = (page: Page, name: string) => page.screenshot({ path: join(shots, `${name}.png`) });

const told = async (engine: Engine, entity: string) =>
  settled(await engine.agent.call<History>("ai.history", { entity, seconds: 60 }));

/** Presses a key of the game for two ticks. */
async function press(engine: Engine, code: string) {
  const { tick } = (await engine.agent.call("sim.step", { ticks: 1 })) as { tick?: number };
  const at = tick ?? 1;
  const key = (on: number, pressed: boolean) => ({ tick: on, event: { Key: { key: code, pressed } } });
  await engine.agent.call("input.inject", { events: [key(at + 1, true), key(at + 3, false)], actor: "agent:test#1" });
  await engine.agent.call("sim.step", { ticks: 5 });
}

async function start(page: Page, engine: Engine) {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(page.getByRole("tree", { name: "Project files" })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "Step 1 tick" }).click();
}

/** Every number on a lit card is one of a running step's, and every running step's card is lit. */
async function expectLit(brain: Locator, running: number[]) {
  await expect
    .poll(async () => {
      const numbers = await brain
        .locator('.cn-brain-card[data-running="true"] i')
        .evaluateAll((all) => all.map((i) => Number(i.textContent)));
      return numbers.sort((a, b) => a - b);
    })
    .toEqual([...running].sort((a, b) => a - b));
}

test("the_lit_branch_is_what_the_actor_runs_now_and_before", async ({ page, engine }) => {
  await start(page, engine);
  await press(engine, "Digit3");
  await engine.agent.call("sim.step", { ticks: 180 });
  const ask = { with: ["ai.Brain"], select: ["Name", "ai.Brain"], world: "play" };
  const { rows } = await engine.agent.call<{ rows: { id: string; components: { "ai.Brain": { tree: string } } }[] }>(
    "query.run",
    ask,
  );
  const actor = rows[0];
  if (actor === undefined) throw new Error("no actor");
  const tree = actor.components["ai.Brain"].tree;
  await page.getByRole("tree", { name: "Project files" }).getByText(tree.replace("ai/", "")).dblclick();
  const brain = page.getByRole("group", { name: `Behavior: ${tree}` });
  const bar = brain.getByRole("group", { name: "Watching" });
  await expect(bar.getByText("As it happens")).toBeVisible();

  const now = await told(engine, actor.id);
  await expectLit(brain, now.moments.at(-1)?.running ?? []);
  await expect(brain.getByText("What it knows")).toBeVisible();
  await expect(brain.locator(".cn-brain-lit")).not.toHaveCount(0);
  await expect(brain.getByText("Player")).toBeVisible();
  await shot(page, "live");

  await engine.agent.call("sim.step", { ticks: 90 });
  const later = await told(engine, actor.id);
  await expectLit(brain, later.moments.at(-1)?.running ?? []);

  // Back to the newest moment that ran something else.
  const count = later.moments.length;
  await bar.getByRole("button", { name: "‹ Back" }).click();
  await expect(bar.getByText(`moment ${count - 1} of ${count}`)).toBeVisible();
  await expectLit(brain, later.moments.at(-2)?.running ?? []);
  await bar.getByRole("button", { name: "‹ Back" }).click();
  await expectLit(brain, later.moments.at(-3)?.running ?? []);
  await shot(page, "back");
  await bar.getByRole("button", { name: "Now" }).click();
  await expectLit(brain, later.moments.at(-1)?.running ?? []);
});

test("a_click_on_an_actor_leads_to_its_brain_and_the_view_menu_draws_its_senses", async ({ page, engine }) => {
  await start(page, engine);
  await press(engine, "Digit2");
  await engine.agent.call("sim.step", { ticks: 30 });
  const picture = page.locator("main img").first();
  const box = await picture.boundingBox();
  if (box === null) throw new Error("no picture");
  const { view } = await engine.agent.call<{ view: unknown }>("viewport.navigate", {});
  const size = { width: Math.round(box.width), height: Math.round(box.height) };
  const { rows } = await engine.agent.call<{ rows: { id: string }[] }>("query.run", {
    with: ["ai.Brain"],
    world: "play",
  });
  // A click lands on the body, a child of the actor.
  const actors = new Set(rows.map((r) => r.id));
  const parents = new Map<string, string | undefined>();
  const parentOf = async (id: string) => {
    if (!parents.has(id)) {
      const part = await engine.agent.call<{ components: { Parent?: string } }>("entity.get", { id, world: "play" });
      parents.set(id, part.components.Parent);
    }
    return parents.get(id) ?? "";
  };
  let at: { x: number; y: number } | undefined;
  for (let y = 10; y < size.height && at === undefined; y += 24)
    for (let x = 10; x < size.width && at === undefined; x += 24) {
      const hit = await engine.agent.call<{ entity: string | null }>("viewport.pick", {
        view,
        x,
        y,
        ...size,
        world: "play",
      });
      if (hit.entity !== null && actors.has(await parentOf(hit.entity))) at = { x: x + 1, y: y + 1 };
    }
  if (at === undefined) throw new Error("no actor in view");
  await page.getByRole("button", { name: "View options" }).click();
  await page.getByRole("menuitemcheckbox", { name: "AI: what they sense" }).click();
  await page.mouse.click(box.x + at.x, box.y + at.y);
  await expect(page.getByRole("button", { name: /^Watch .* think$/ })).toBeVisible();
  await shot(page, "picked");
  await page.getByRole("button", { name: /^Watch .* think$/ }).click();
  await expect(page.getByRole("group", { name: "Watching" }).getByText("As it happens")).toBeVisible();
  await shot(page, "from-the-game");
});

/** Checkpoint 3's path: a brain made editable, given to an actor, changed in play, applied, watched. */
test("a_changed_brain_is_applied_and_watched", async ({ page, engine }) => {
  await start(page, engine);
  const files = page.getByRole("tree", { name: "Project files" });
  await files.getByText("skirmisher.bt.ron").dblclick();
  await page.getByRole("button", { name: "Convert" }).click();
  const path = "ai/skirmisher.graph.ron";
  const brain = page.getByRole("group", { name: `Behavior: ${path}` });
  await expect(brain.getByText("no problems")).toBeVisible();

  await files.getByText("brute.profile.ron").dblclick();
  const box = page.getByLabel("Brain", { exact: true });
  await box.fill(path);
  await box.press("Enter");
  await expect.poll(() => readFileSync(join(engine.dir, "ai/brute.profile.ron"), "utf8")).toContain(path);
  // The button opens the brain the form shows, which follows the file.
  await expect(box).toHaveValue(path);
  await page.getByRole("button", { name: "Open its brain" }).click();

  // Play starts afresh with the new profile: during play the engine looks for changed ones only
  // four times a second, and an actor made before that has the old brain.
  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(page.getByRole("status", { name: "Simulation running" })).toBeHidden();
  await page.getByRole("button", { name: "Step 1 tick" }).click();
  await expect(page.getByRole("status", { name: "Simulation running" })).toBeVisible();
  await press(engine, "Digit2");
  await engine.agent.call("sim.step", { ticks: 60 });
  const bar = brain.getByRole("group", { name: "Watching" });
  await expect(bar.getByText("As it happens")).toBeVisible();
  const lit = brain.locator('.cn-brain-card[data-running="true"]');
  await expect(lit).not.toHaveCount(0);

  // A changed setting shows as not applied; the steps still light as the actor runs them.
  await brain.getByText("Wait 0.5 s").click();
  const seconds = brain.getByLabel("Seconds");
  await seconds.fill("0.75");
  await seconds.press("Enter");
  const apply = brain.getByRole("button", { name: "Apply", exact: true });
  await expect(apply).toBeEnabled();
  await expect(lit).not.toHaveCount(0);
  await apply.click();
  await expect(brain.getByRole("button", { name: "Applied" })).toBeVisible();
  await engine.agent.call("sim.step", { ticks: 30 });
  await expect(lit).not.toHaveCount(0);
  await expect(bar.getByText("As it happens")).toBeVisible();
  await shot(page, "applied");
});
