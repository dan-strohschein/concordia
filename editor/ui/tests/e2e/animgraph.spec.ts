// The Animation Blueprint editor end to end (M20 20.12–20.14, ADR-0422): a graph an agent wrote
// opens from the FileSystem in its own tab; the viewport plays it; the palette, Details, My
// Blueprint and Tidy each write the .animgraph.ron through `animgraph.apply`. A State Machine opens
// on a double-click: states are added, transitions drawn rim to rim, rules checked as they are
// typed, and a state's own graph opened. Live (20.14): the Anim Preview Editor's values and
// triggers move the glowing state, and a clip dragged from the Asset Browser becomes a Sequence Player.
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

test("a_state_machine_takes_states_transitions_and_rules", async ({ page, engine }) => {
  const shots = join(REPO, "target/m20/20.13");
  mkdirSync(shots, { recursive: true });
  await engine.agent.call("animgraph.apply", {
    path: GRAPH,
    actor: "agent:test#1",
    edits: [
      { AddParameter: { name: "speed", value: { Float: 0 } } },
      { AddNode: { name: "idle", node: { Clip: { clip: `${MODEL}#clip/idle` } } } },
      { AddNode: { name: "walk", node: { Clip: { clip: `${MODEL}#clip/walk` } } } },
      {
        AddNode: {
          name: "locomotion",
          node: {
            StateMachine: {
              states: { Idle: "idle", Walk: "walk" },
              start: "Idle",
              transitions: [
                { from: "Idle", to: "Walk", advance: "Auto", expression: "speed > 0.5", xfade: 0.2 },
                { from: "Walk", to: "Idle", advance: "Auto", expression: "speed <= 0.5", xfade: 0.2 },
              ],
            },
          },
        },
      },
      { SetRoot: { name: "locomotion" } },
    ],
  });
  const file = join(engine.dir, GRAPH);
  await page.setViewportSize({ width: 1920, height: 1080 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("hero.animgraph.ron")).toBeVisible({ timeout: 30_000 });
  await files.getByText("hero.animgraph.ron").dblclick();
  const editor = page.getByLabel(`Animation Blueprint: ${GRAPH}`);
  await expect(editor.getByRole("status", { name: "Compile status" })).toHaveText("Compiled", { timeout: 30_000 });
  // The AnimGraph shows the machine; its states' nodes live in the states' own graphs.
  await expect(editor.getByTestId("anim-card-locomotion")).toBeVisible();
  await expect(editor.getByTestId("anim-card-idle")).toHaveCount(0);

  // Double-click opens the machine: Entry, two states, two arrows.
  await editor.getByTestId("anim-card-locomotion").dblclick();
  const machine = editor.getByLabel("State machine locomotion");
  await expect(machine.getByTestId("state-Idle")).toBeVisible();
  await expect(machine.getByTestId("state-Walk")).toBeVisible();
  await expect(machine.getByRole("button", { name: "transition Idle to Walk" })).toBeVisible();
  await expect(editor.getByRole("navigation", { name: "Breadcrumbs" })).toContainText("locomotion");
  await page.screenshot({ path: join(shots, "machine.png") });

  // A new state from the palette, then a transition dragged from Idle's rim onto it.
  await editor.getByRole("listbox", { name: "Anim nodes" }).getByText("State", { exact: true }).click();
  await expect(machine.getByTestId("state-State")).toBeVisible();
  const idle = await machine.getByTestId("state-Idle").boundingBox();
  const fresh = await machine.getByTestId("state-State").boundingBox();
  if (idle === null || fresh === null) throw new Error("states not laid out");
  // The rim: just outside the state's edge.
  await page.mouse.move(idle.x + idle.width + 3, idle.y + idle.height / 2);
  await page.mouse.down();
  await page.mouse.move(fresh.x + fresh.width / 2, fresh.y + fresh.height / 2, { steps: 12 });
  await page.mouse.up();
  await expect.poll(() => readFileSync(file, "utf8")).toMatch(/from: "Idle",[^)]*to: "State"/);

  // Its rule: typed, checked live, saved on Enter.
  await machine.getByRole("button", { name: "transition Idle to State" }).click();
  const details = editor.getByLabel("Transition Idle to State");
  const expression = details.getByLabel("Expression", { exact: true });
  await expression.fill("speed >");
  await expect(details.getByRole("status", { name: "Expression check" })).toContainText("Column");
  await page.screenshot({ path: join(shots, "rule-error.png") });
  await expression.fill("speed > 2");
  await expect(details.getByRole("status", { name: "Expression check" })).toHaveText("✓ Valid");
  await expression.press("Enter");
  await expect.poll(() => readFileSync(file, "utf8")).toContain('expression: Some("speed > 2")');
  await page.screenshot({ path: join(shots, "rule-valid.png") });

  // The new state's graph: empty until a Sequence Player is added, which becomes its pose.
  await machine.getByTestId("state-State").dblclick();
  await expect(editor.getByTestId("anim-card-Output Animation Pose")).toBeVisible();
  await editor.getByRole("listbox", { name: "Anim nodes" }).getByText("Sequence Player").click();
  await expect.poll(() => readFileSync(file, "utf8")).toMatch(/"State": "\w+"/);
  await expect(editor.getByRole("status", { name: "Compile status" })).toHaveText("Compiled", { timeout: 10_000 });
  await page.screenshot({ path: join(shots, "state-graph.png") });
});

test("the_live_preview_follows_variables_and_triggers", async ({ page, engine }) => {
  const shots = join(REPO, "target/m20/20.14");
  mkdirSync(shots, { recursive: true });
  await engine.agent.call("animgraph.apply", {
    path: GRAPH,
    actor: "agent:test#1",
    edits: [
      { AddParameter: { name: "speed", value: { Float: 0 } } },
      { AddParameter: { name: "stop", value: "Trigger" } },
      { AddNode: { name: "idle", node: { Clip: { clip: `${MODEL}#clip/idle` } } } },
      { AddNode: { name: "walk", node: { Clip: { clip: `${MODEL}#clip/walk` } } } },
      {
        AddNode: {
          name: "locomotion",
          node: {
            StateMachine: {
              states: { Idle: "idle", Walk: "walk" },
              start: "Idle",
              transitions: [
                { from: "Idle", to: "Walk", advance: "Auto", expression: "speed > 0.5", xfade: 0.6 },
                { from: "Walk", to: "Idle", advance: "Auto", condition: "stop", xfade: 0.6 },
              ],
            },
          },
        },
      },
      { SetRoot: { name: "locomotion" } },
    ],
  });
  const file = join(engine.dir, GRAPH);
  await page.setViewportSize({ width: 1920, height: 1080 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("hero.animgraph.ron")).toBeVisible({ timeout: 30_000 });
  await files.getByText("hero.animgraph.ron").dblclick();
  const editor = page.getByLabel(`Animation Blueprint: ${GRAPH}`);
  await expect(editor.getByRole("status", { name: "Compile status" })).toHaveText("Compiled", { timeout: 30_000 });
  // The machine plays live: its card weighs in at 100%, and Idle, the start, glows.
  await expect(editor.getByLabel("locomotion weight")).toHaveText("100%", { timeout: 30_000 });
  await editor.getByTestId("anim-card-locomotion").dblclick();
  const machine = editor.getByLabel("State machine locomotion");
  await expect(machine.getByTestId("state-Idle")).toHaveAttribute("data-live", "active", { timeout: 30_000 });
  await expect(machine.getByTestId("state-Walk")).not.toHaveAttribute("data-live", "active");
  const panel = editor.getByRole("tabpanel", { name: "Anim Preview Editor" });
  const time = Number.parseFloat((await panel.getByLabel("Preview time").textContent()) ?? "0");
  await expect
    .poll(async () => Number.parseFloat((await panel.getByLabel("Preview time").textContent()) ?? "0"), {
      timeout: 30_000,
    })
    .toBeGreaterThan(time);

  // speed > 0.5: the machine crosses to Walk, which glows; the variable is changed, not saved.
  await panel.getByLabel("speed", { exact: true }).fill("1");
  await expect(machine.getByTestId("state-Walk")).toHaveAttribute("data-live", "active", { timeout: 30_000 });
  await page.screenshot({ path: join(shots, "walking.png") });
  expect(readFileSync(file, "utf8")).toMatch(/"speed": Float\(0(\.0)?\)/);

  // Only stop leaves Walk: speed back to 0 keeps it there; Fire stop goes back to Idle.
  await panel.getByLabel("speed", { exact: true }).fill("0");
  await page.waitForTimeout(500);
  await expect(machine.getByTestId("state-Walk")).toHaveAttribute("data-live", "active");
  await panel.getByRole("button", { name: "Fire stop" }).click();
  await expect(machine.getByTestId("state-Idle")).toHaveAttribute("data-live", "active", { timeout: 30_000 });
  await page.screenshot({ path: join(shots, "fired.png") });

  // Apply to Defaults saves the preview value (one apply).
  await panel.getByLabel("speed", { exact: true }).fill("0.25");
  await panel.getByRole("button", { name: "Apply to Defaults" }).click();
  await expect.poll(() => readFileSync(file, "utf8"), { timeout: 30_000 }).toMatch(/"speed": Float\(0\.25\)/);
  await expect(panel.getByRole("button", { name: "Apply to Defaults" })).toBeDisabled();

  // A state's graph: the playing node's card shows its weight (so play Walk again: the last cross-fade
  // out of it may be over). A clip dragged in from the Asset
  // Browser becomes a Sequence Player where it is dropped.
  await panel.getByLabel("speed", { exact: true }).fill("1");
  await expect(machine.getByTestId("state-Walk")).toHaveAttribute("data-live", "active", { timeout: 30_000 });
  await machine.getByTestId("state-Walk").dblclick();
  await expect(editor.getByLabel("walk weight")).toBeVisible({ timeout: 30_000 });
  await page.screenshot({ path: join(shots, "state-live.png") });
  await editor.getByRole("tab", { name: "Asset Browser" }).click();
  const canvas = editor.getByLabel("State graph", { exact: true });
  await editor.getByRole("option", { name: /^idle/ }).dragTo(canvas, { targetPosition: { x: 200, y: 200 } });
  await expect.poll(() => readFileSync(file, "utf8"), { timeout: 30_000 }).toMatch(/"idle_2": Clip/);
  await page.screenshot({ path: join(shots, "dropped.png") });
});
