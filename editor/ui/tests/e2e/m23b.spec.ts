// M23b gate, items 2 and 3 (item 1 is behavior.spec.ts's hand-built brain): a brain changed by hand
// is applied to an actor in play, which then does what the new one says and still knows what it
// knew; and a session that is watched plays exactly like one that isn't.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import type { Page } from "@playwright/test";

import { type History, type Known, settled } from "../../src/behavior/watch";
import { type Engine, expect, REPO, test } from "./engine";

test.use({ project: { example: "m23-test-room", scene: "scenes/test_room.scene.ron" } });

const shots = join(REPO, "target/m23/23b.5");
mkdirSync(shots, { recursive: true });

const BRAIN = "ai/seeker.graph.ron";
const PROFILE = "ai/brute.profile.ron";
/** Runs at whoever it senses. `seen` is set by a step the new brain no longer has. */
const SEEKER = `BehaviorTree(
    keys: { "call": Text, "call_position": Vec3, "frightened": Bool, "home": Vec3, "in_danger": Bool, "place": Vec3, "seen": Bool, "threat": Entity },
    nodes: [
        (kind: Sequence, end: 4),
        (kind: Task(SetBlackboard(key: "seen", value: Bool(true))), end: 2, name: "Remember it"),
        (kind: Task(MoveTo(key: "threat", follow: true, pace: Run)), end: 3, name: "Give chase"),
        (kind: Task(Wait(seconds: 0.1)), end: 4),
    ],
)
`;

const step = (engine: Engine, ticks: number) => engine.agent.call<{ world_hash: string }>("sim.step", { ticks });

/** Starts play and brings in the brute (the room's key 2). */
async function bringIn(engine: Engine) {
  await step(engine, 1);
  const key = (tick: number, pressed: boolean) => ({ tick, event: { Key: { key: "Digit2", pressed } } });
  await engine.agent.call("input.inject", { events: [key(2, true), key(4, false)], actor: "agent:test#1" });
  await step(engine, 9);
}

type Row = { id: string; components: { Transform: { translation: [number, number, number] } } };
async function brute(engine: Engine) {
  const ask = { with: ["ai.Brain"], select: ["Transform"], world: "play" };
  const { rows } = await engine.agent.call<{ rows: Row[] }>("query.run", ask);
  const [row] = rows;
  if (row === undefined) throw new Error("no actor");
  return { id: row.id, at: row.components.Transform.translation };
}
const history = async (engine: Engine, entity: string) =>
  settled(await engine.agent.call<History>("ai.history", { entity, seconds: 60 }));
const known = (h: History, key: string): Known | undefined => h.knows[key];
const far = (a: readonly number[], b: readonly number[]) =>
  Math.hypot((a[0] ?? 0) - (b[0] ?? 0), (a[2] ?? 0) - (b[2] ?? 0));

async function openBrain(page: Page, engine: Engine) {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const file = page.getByRole("tree", { name: "Project files" }).getByText("seeker.graph.ron");
  await expect(file).toBeVisible({ timeout: 30_000 });
  await file.dblclick();
  return page.getByRole("group", { name: `Behavior: ${BRAIN}` });
}

test("a_watched_actor_takes_a_new_brain_and_keeps_what_it_knew", async ({ page, engine }) => {
  writeFileSync(join(engine.dir, "ai/seeker.bt.ron"), SEEKER);
  await engine.agent.call("ai.convert", { path: "ai/seeker.bt.ron" });
  await engine.agent.call("ai.file_edit", {
    path: PROFILE,
    changes: [{ at: "/brain", value: BRAIN }],
  });

  // The same session, first with nobody looking.
  await bringIn(engine);
  const unwatched = (await step(engine, 60)).world_hash;
  await engine.agent.call("sim.stop");

  const brain = await openBrain(page, engine);
  await expect(brain.getByText("Give chase")).toBeVisible();
  await bringIn(engine);
  const bar = brain.getByRole("group", { name: "Watching" });
  await expect(bar.getByText("As it happens")).toBeVisible();
  const lit = brain.locator('.cn-brain-card[data-running="true"]');
  await expect(lit.filter({ hasText: "Give chase" })).toBeVisible();
  const start = await brute(engine);
  expect((await step(engine, 60)).world_hash).toBe(unwatched);

  const chasing = await brute(engine);
  expect(far(start.at, chasing.at)).toBeGreaterThan(0.5);
  const before = await history(engine, chasing.id);
  expect(known(before, "threat")).toBeDefined();

  expect(known(before, "seen")).toEqual({ Bool: true });

  // By hand: it no longer chases, nor sets `seen`; it stands and waits.
  const card = (title: string) => brain.locator(".cn-brain-card").filter({ hasText: title });
  for (const title of ["Remember it", "Give chase"]) {
    await card(title).click();
    await brain.getByRole("button", { name: "Delete", exact: true }).click();
    await expect(card(title)).toHaveCount(0);
  }
  await card("Wait 0.1 s").click();
  const seconds = brain.getByLabel("Seconds");
  await seconds.fill("30");
  await seconds.press("Enter");
  await expect(card("Wait 30 s")).toBeVisible();
  // Until Apply, the actor goes on as before.
  await step(engine, 30);
  const still = await brute(engine);
  expect(far(chasing.at, still.at)).toBeGreaterThan(0.2);
  await brain.getByRole("button", { name: "Apply", exact: true }).click();
  await expect(brain.getByRole("button", { name: "Applied" })).toBeVisible();

  // A moment to slow down, then it stays where it is.
  await step(engine, 45);
  const stopped = await brute(engine);
  await step(engine, 60);
  expect(far(stopped.at, (await brute(engine)).at)).toBeLessThan(0.05);
  await expect(lit.filter({ hasText: "Wait 30 s" })).toBeVisible();
  const after = await history(engine, chasing.id);
  expect(known(after, "threat")).toEqual(known(before, "threat"));
  expect(known(after, "seen")).toEqual(known(before, "seen"));
  const numbers = await lit.locator("i").evaluateAll((all) => all.map((i) => Number(i.textContent)));
  expect(numbers.sort((a, b) => a - b)).toEqual([...(after.moments.at(-1)?.running ?? [])].sort((a, b) => a - b));
  await page.screenshot({ path: join(shots, "applied.png") });
});
