// The behavior editor's panels end to end (M23b 23b.3), one round trip each: a profile's form, what a
// brain remembers, a score curve, and a position query with “Try it”. Undo gives every file back
// byte for byte.
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

import type { Locator, Page } from "@playwright/test";

import { type Engine, expect, REPO, test } from "./engine";

test.use({ project: { example: "m23-test-room", scene: "scenes/test_room.scene.ron" } });

const shots = join(REPO, "target/m23/23b.3");
mkdirSync(shots, { recursive: true });
const shot = (page: Page, name: string) => page.screenshot({ path: join(shots, `${name}.png`) });
const files = (page: Page) => page.getByRole("tree", { name: "Project files" });
const text = (engine: Engine, path: string) => readFileSync(join(engine.dir, path), "utf8");

async function openFile(page: Page, engine: Engine, name: string) {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const file = files(page).getByText(name);
  await expect(file).toBeVisible({ timeout: 30_000 });
  await file.dblclick();
}

async function type(box: Locator, value: string) {
  await box.fill(value);
  await box.press("Enter");
}

/** Undoes `times` gestures with nothing being typed in. */
async function undo(page: Page, heading: Locator, times: number) {
  await heading.click();
  for (let i = 0; i < times; i++) await page.keyboard.press("ControlOrMeta+z");
}

test("a_profile_is_edited_in_its_own_tab_and_undone", async ({ page, engine }) => {
  const path = "ai/swarmer.profile.ron";
  const before = text(engine, path);
  await openFile(page, engine, "swarmer.profile.ron");
  await expect(page.getByRole("tab", { name: "swarmer profile", selected: true })).toBeVisible();
  const form = page.getByRole("group", { name: `Profile: ${path}` });
  const field = (name: string) => form.getByLabel(name, { exact: true });
  await expect(field("Running speed")).toHaveValue("5.5");
  // Not in the file, so the engine's default shows.
  await expect(field("View cone")).not.toHaveValue("");
  await shot(page, "profile");
  // Every section can be reached by scrolling down.
  await form.getByRole("heading", { name: "What it starts out knowing" }).scrollIntoViewIfNeeded();
  await expect(form.getByRole("heading", { name: "Calling others" })).toBeInViewport();
  await shot(page, "profile-more");

  await type(field("Running speed"), "6");
  await expect.poll(() => text(engine, path)).toContain("run: 6.0");
  await type(field("Running speed"), "fast");
  await expect(form.getByText("Type a number.")).toBeVisible();
  await field("Running speed").press("Escape");
  await form.getByRole("button", { name: "Reset Hears" }).click();
  await expect.poll(() => text(engine, path)).not.toContain("hearing_range");
  await type(field("Gives up after"), "12");
  await expect.poll(() => text(engine, path)).toContain("after_seconds: At(12.0)");

  await field("New variant").fill("hurt");
  await field("New variant").press("Enter");
  await expect(form.getByRole("tab", { name: "hurt", selected: true })).toBeVisible();
  // A variant starts from the profile.
  await expect(field("Running speed")).toHaveValue("6");
  await type(field("Running speed"), "2");
  await expect.poll(() => text(engine, path)).toContain('"hurt": (moves: (run: 2.0))');
  await shot(page, "variant");
  await form.getByRole("tab", { name: "Profile" }).click();
  await expect(field("Running speed")).toHaveValue("6");
  expect(text(engine, path)).toContain("// Fast and weak: rushes in and takes short turns.");

  await undo(page, form.getByRole("heading", { name: "Moving" }), 5);
  await expect.poll(() => text(engine, path)).toBe(before);
  await expect(field("Running speed")).toHaveValue("5.5");
  await form.getByRole("button", { name: "Open its brain" }).click();
  await expect(page.getByRole("tab", { name: "skirmisher", selected: true })).toBeVisible();
});

test("a_key_is_renamed_everywhere_as_one_undo_step", async ({ page, engine }) => {
  const users = ["skirmisher.bt.ron", "swarmer.profile.ron", "brute.profile.ron"].map((f) => `ai/${f}`);
  const before = users.map((path) => text(engine, path));
  await openFile(page, engine, "skirmisher.bt.ron");
  const brain = page.getByRole("group", { name: "Behavior: ai/skirmisher.bt.ron" });
  const details = brain.getByRole("complementary", { name: "Brain details" });
  await details.getByRole("button", { name: "threat", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Rename threat" });
  await dialog.getByLabel("New name").fill("call");
  await expect(dialog.getByRole("alert")).toContainText("the engine fills");
  await expect(dialog.getByRole("button", { name: "Rename" })).toBeDisabled();
  await dialog.getByLabel("New name").fill("foe");
  for (const path of users) await expect(dialog.getByRole("list", { name: "Files that change" })).toContainText(path);
  await shot(page, "rename");
  expect(users.map((path) => text(engine, path))).toEqual(before);
  await dialog.getByRole("button", { name: "Rename" }).click();
  await expect(details.getByRole("button", { name: "foe", exact: true })).toBeVisible();
  for (const path of users) {
    expect(text(engine, path)).toContain('"foe"');
    expect(text(engine, path)).not.toContain('"threat"');
  }
  await undo(page, details.getByRole("heading", { name: "What it remembers" }), 1);
  await expect(details.getByRole("button", { name: "threat", exact: true })).toBeVisible();
  expect(users.map((path) => text(engine, path))).toEqual(before);
});

test("a_score_curve_is_shaped_by_hand", async ({ page, engine }) => {
  const path = "ai/picker.graph.ron";
  const id = (n: number) => `01900000-0000-7000-8000-00000000000${n}`;
  const node = (n: number, op: string) => ({ AddNode: { id: id(n), op, at: null } });
  const link = (a: number, from_pin: string, b: number) => ({
    ConnectExec: { from: id(a), from_pin, to: id(b), to_pin: "in" },
  });
  const set = (n: number, pin: string, value: object) => ({ SetValue: { node: id(n), pin, value } });
  await engine.agent.call("graph.apply", {
    path,
    kind: "Behavior",
    actor: "agent:test#1",
    edits: [
      { SetVariable: { name: "worry", ty: "f32", default: null } },
      ...["root", "utility", "option", "wait"].map((op, n) => node(n, `behavior.${op}`)),
      set(2, "name", { Text: "hide" }),
      set(3, "seconds", { Float: 1 }),
      link(0, "child", 1),
      link(1, "child0", 2),
      link(2, "child", 3),
    ],
  });
  await openFile(page, engine, "picker.graph.ron");
  const brain = page.getByRole("group", { name: `Behavior: ${path}` });
  await brain.locator(".cn-brain-card").filter({ hasText: "Wait 1 s" }).click();
  const details = brain.getByRole("complementary", { name: "Step details" });
  await details.getByRole("button", { name: "Add a factor" }).click();
  const curve = details.getByRole("group", { name: "factor 1" });
  await curve.getByLabel("Shape").selectOption("points");
  const point = curve.getByRole("button", { name: "Point 1 at 0, 0" });
  const [from, box] = [await point.boundingBox(), await curve.locator("svg").boundingBox()];
  if (from === null || box === null) throw new Error("curve not on screen");
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(from.x + from.width / 2, box.y + box.height / 2, { steps: 6 });
  await page.mouse.up();
  await expect(curve.getByRole("button", { name: "Point 1 at 0, 0.5" })).toBeVisible();
  await shot(page, "curve");
  await expect.poll(() => text(engine, path)).toContain('Text("0 0.5, 1 1")');
  expect(text(engine, path)).toContain('Text("worry")');
  await expect(brain.getByText("no problems")).toBeVisible();
  // The factor, its shape and the drag are three undo steps.
  await undo(page, details.getByRole("heading", { name: "Wait 1 s" }), 3);
  await expect(details.getByRole("group", { name: "factor 1" })).toHaveCount(0);
});

test("a_position_query_is_edited_and_tried", async ({ page, engine }) => {
  const path = "ai/firing_spot.query.ron";
  const before = text(engine, path);
  await openFile(page, engine, "firing_spot.query.ron");
  const panel = page.getByRole("group", { name: `Position query: ${path}` });
  await type(panel.getByLabel("Points each of the points"), "20");
  await expect.poll(() => text(engine, path)).toContain("count: 20");
  await panel.getByRole("button", { name: "Add a rule" }).click();
  await panel.getByLabel("That are of rule 3").selectOption("within limits");
  await expect.poll(() => text(engine, path)).toContain("Within(");
  await expect(panel.getByRole("img", { name: "Curve of score 2" })).toBeVisible();

  await expect(panel.getByText("Press Play, then pick an actor")).toBeVisible();
  // The room's key 3 brings in an archer, which soon sees the player.
  await engine.agent.call("sim.step", { ticks: 5 });
  const key = (tick: number, pressed: boolean) => ({ tick, event: { Key: { key: "Digit3", pressed } } });
  await engine.agent.call("input.inject", { events: [key(6, true), key(8, false)], actor: "agent:test#1" });
  await engine.agent.call("sim.step", { ticks: 120 });
  await expect(panel.getByLabel("Actor").getByRole("option")).not.toHaveCount(0);
  await panel.getByRole("button", { name: "Try it" }).click();
  await expect(panel.getByRole("status")).toContainText(/^40 points/);
  await expect(panel.locator(".cn-try-map circle")).toHaveCount(40);
  await shot(page, "query");
  await engine.agent.call("sim.stop");
  await undo(page, panel.getByRole("heading", { name: "Points to look at" }), 3);
  await expect.poll(() => text(engine, path)).toBe(before);
});

test("a_profile_and_a_position_query_are_made_from_the_file_menu", async ({ page, engine }) => {
  await openFile(page, engine, "skirmisher.bt.ron");
  const make = async (what: string, path: string) => {
    await page.getByRole("menuitem", { name: "File", exact: true }).click();
    await page.getByRole("menuitem", { name: `${what}…` }).click();
    const ask = page.getByRole("dialog", { name: what });
    await ask.getByRole("textbox").fill(path);
    await ask.getByRole("button", { name: "Create" }).click();
  };
  // The new profile uses the brain whose tab shows.
  await expect(page.getByRole("tab", { name: "skirmisher", selected: true })).toBeVisible();
  const profile = "ai/kinds/scout.profile.ron";
  await make("New Profile", profile);
  const form = page.getByRole("group", { name: `Profile: ${profile}` });
  await expect(form.getByLabel("Brain", { exact: true })).toHaveValue("ai/skirmisher.bt.ron");
  await type(form.getByLabel("Running speed", { exact: true }), "6");
  await expect.poll(() => text(engine, profile)).toContain("run: 6.0");

  const query = "ai/kinds/corner.query.ron";
  await make("New Position Query", query);
  const panel = page.getByRole("group", { name: `Position query: ${query}` });
  await expect(panel.getByLabel("Points each of the points")).toHaveValue("12");
  const { problem } = await engine.agent.call<{ problem: string | null }>("ai.query_read", { path: query });
  expect(problem ?? null).toBeNull();
  await shot(page, "new-query");

  const before = text(engine, profile);
  await make("New Profile", profile);
  await expect(page.getByRole("dialog", { name: "New Profile" })).toContainText("already exists");
  expect(text(engine, profile)).toBe(before);
});
