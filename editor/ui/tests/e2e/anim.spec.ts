// The Animation Sequence editor end to end (M20 20.4, ADR-0420): a model's clip opens from the
// FileSystem in its own tab with a rendered viewport and the read-only banner; the transport plays,
// pauses, steps and loops; Create Editable Copy writes a .clip.ron and opens it.
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

import type { Locator, Page } from "@playwright/test";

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

// M20 20.5: the panels on the real engine. The Skeleton Tree lists the model's bones and a pick
// highlights one; Preview Scene Settings change the render; the Asset Browser previews a clip.
test("the_panels_select_bones_change_the_scene_and_preview_clips", async ({ page, engine }) => {
  const shots = join(REPO, "target/m20/20.5");
  mkdirSync(shots, { recursive: true });
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  const caret = files.getByRole("button", { name: "Show mannequin.glb's animations" });
  await expect(caret).toBeVisible({ timeout: 30_000 });
  await caret.click();
  await files.getByText("walk", { exact: true }).dblclick();
  const picture = page.getByRole("img", { name: "Animation viewport" }).locator("img");
  await expect(picture).toBeVisible({ timeout: 60_000 });

  await page.getByRole("tab", { name: "Skeleton Tree" }).click();
  const tree = page.getByRole("tree", { name: "Skeleton Tree" });
  await expect(tree.getByRole("treeitem").first()).toBeVisible({ timeout: 20_000 });
  const bones = await tree.getByRole("treeitem").count();
  expect(bones).toBeGreaterThan(5);
  const before = await picture.getAttribute("src");
  const chosen = tree.getByRole("treeitem").nth(3);
  const name = await chosen.getAttribute("aria-label");
  await chosen.click();
  await expect(chosen).toHaveAttribute("aria-selected", "true");
  await expect.poll(() => picture.getAttribute("src"), { timeout: 20_000 }).not.toBe(before);
  await page.getByRole("tab", { name: "Details", exact: true }).click();
  await expect(page.getByLabel(`Bone ${name}`)).toBeVisible();
  await page.getByRole("searchbox", { name: "Search Skeleton Tree" }).fill(String(name));
  await expect(tree.getByRole("treeitem", { name: String(name) })).toBeVisible();
  await page.screenshot({ path: join(shots, "bone-selected.png") });

  await page.getByRole("tab", { name: "Preview Scene Settings" }).click();
  const lit = await picture.getAttribute("src");
  await page.getByRole("radio", { name: "Checker" }).click();
  await expect.poll(() => picture.getAttribute("src"), { timeout: 20_000 }).not.toBe(lit);
  await page.waitForTimeout(1500); // the settled frame follows the quick one
  await page.screenshot({ path: join(shots, "scene-settings.png") });

  const browser = page.getByRole("listbox", { name: "Animations" });
  await expect(browser.getByRole("option").first()).toBeVisible({ timeout: 20_000 });
  const other = browser.getByRole("option").filter({ hasNotText: /^walk/ }).first();
  await other.click();
  await expect(page.getByRole("status").filter({ hasText: "Previewing" })).toBeVisible();
  await page.screenshot({ path: join(shots, "asset-browser-preview.png") });
});

// M20 20.6: notifies on the real engine. On a text clip: add one from the track menu, drag it, rename
// it, then Ctrl+Z undoes the rename. On an imported clip the notify lands in the model's .import.ron.
test("notifies_are_added_dragged_renamed_and_undone", async ({ page, engine }) => {
  const shots = join(REPO, "target/m20/20.6");
  mkdirSync(shots, { recursive: true });
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("wave.clip.ron")).toBeVisible({ timeout: 30_000 });
  await files.getByText("wave.clip.ron").dblclick();
  await expect(page.getByRole("img", { name: "Animation viewport" }).locator("img")).toBeVisible({ timeout: 60_000 });

  const scrub = page.getByRole("slider", { name: "Scrub" });
  const box = await scrub.boundingBox();
  if (box === null) throw new Error("no scrub bar");
  await page.mouse.click(box.x + box.width * 0.25, box.y + box.height / 2);
  const shownFrame = Number((await page.getByLabel("Frame", { exact: true }).textContent())?.split(" ")[0]);
  expect(shownFrame).toBeGreaterThan(0);

  await page.getByRole("button", { name: "Track 1 menu" }).click();
  await page.getByRole("menuitem", { name: "Add Notify…" }).click();
  await page.getByRole("textbox", { name: "Notify name" }).fill("footstep");
  await page.getByRole("button", { name: "OK" }).click();
  const added = page.getByRole("listitem", { name: `footstep at ${shownFrame}` });
  await expect(added).toBeVisible({ timeout: 10_000 });
  await expect
    .poll(() => readFileSync(join(engine.dir, "assets/anim/clips/wave.clip.ron"), "utf8"))
    .toContain("footstep");

  const from = await added.boundingBox();
  if (from === null) throw new Error("no notify");
  await page.mouse.move(from.x + 5, from.y + from.height / 2);
  await page.mouse.down();
  for (let i = 1; i <= 10; i++) await page.mouse.move(from.x + 5 + i * 8, from.y + from.height / 2);
  await page.mouse.up();
  const moved = page.getByRole("listitem", { name: /^footstep at / });
  await expect.poll(async () => (await moved.getAttribute("aria-label")) !== `footstep at ${shownFrame}`).toBe(true);

  await moved.click({ button: "right" });
  await page.getByRole("menuitem", { name: /Replace with Notify/ }).click();
  await page.getByRole("textbox", { name: "Notify name" }).fill("stomp");
  await page.getByRole("button", { name: "OK" }).click();
  await expect(page.getByRole("listitem", { name: /^stomp at / })).toBeVisible({ timeout: 10_000 });
  await page.screenshot({ path: join(shots, "text-clip-notify.png") });

  await page.getByLabel("Timeline editor").click({ position: { x: 5, y: 5 } });
  await page.keyboard.press("Control+z");
  await expect(page.getByRole("listitem", { name: /^footstep at / })).toBeVisible({ timeout: 10_000 });
  await expect(page.getByRole("listitem", { name: /^stomp at / })).toHaveCount(0);

  // The imported walk: notifies edit in place, in the model's settings.
  const caret = files.getByRole("button", { name: "Show mannequin.glb's animations" });
  await caret.click();
  await files.getByText("walk", { exact: true }).dblclick();
  await expect(page.getByRole("note")).toContainText("Notifies can still be edited");
  await page.getByRole("button", { name: "Track 1 menu" }).last().click();
  await page.getByRole("menuitem", { name: "Add Notify…" }).click();
  await page.getByRole("textbox", { name: "Notify name" }).fill("heel");
  await page.getByRole("button", { name: "OK" }).click();
  await expect(page.getByRole("listitem", { name: /^heel at / })).toBeVisible({ timeout: 20_000 });
  const sidecar = join(engine.dir, "assets/characters/mannequin.glb.import.ron");
  await expect.poll(() => readFileSync(sidecar, "utf8")).toContain("heel");
  await page.screenshot({ path: join(shots, "imported-clip-notify.png") });
  await page.keyboard.press("Control+z");
  await expect.poll(() => readFileSync(sidecar, "utf8"), { timeout: 10_000 }).not.toContain("heel");
});

// M20 20.7: curves on the real engine. The wave's control curve shows in the dope sheet and the
// curve editor; dragging a key saves it; Add Curve… keys a rig channel; a previewed control value
// changes the render and Key writes it; Ctrl+Z undoes.
test("curves_edit_keys_add_channels_and_key_previewed_values", async ({ page, engine }) => {
  const shots = join(REPO, "target/m20/20.7");
  mkdirSync(shots, { recursive: true });
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("wave.clip.ron")).toBeVisible({ timeout: 30_000 });
  await files.getByText("wave.clip.ron").dblclick();
  const picture = page.getByRole("img", { name: "Animation viewport" }).locator("img");
  await expect(picture).toBeVisible({ timeout: 60_000 });
  const file = join(engine.dir, "assets/anim/clips/wave.clip.ron");
  const channel = "forearm_r_fk.rotation.z";

  const sheet = page.getByRole("grid", { name: "Curve keys" });
  await expect(sheet.getByRole("gridcell", { name: new RegExp(`^${channel} key at`) }).first()).toBeVisible();
  await page.screenshot({ path: join(shots, "dope-sheet.png") });

  await page.getByRole("button", { name: `Curve ${channel} menu` }).click();
  await page.getByRole("menuitem", { name: "Edit Curve" }).click();
  const curve = page.getByRole("img", { name: `Curve ${channel}` });
  await expect(curve).toBeVisible();
  await expect
    .poll(async () => ((await page.getByTestId("curve-path").getAttribute("d")) ?? "").length)
    .toBeGreaterThan(100);
  const key = curve.getByRole("button", { name: `Key ${channel} at 12` });
  const before = readFileSync(file, "utf8");
  const at = await key.boundingBox();
  if (at === null) throw new Error("no key");
  await page.mouse.move(at.x + 4, at.y + 4);
  await page.mouse.down();
  for (let i = 1; i <= 6; i++) await page.mouse.move(at.x + 4, at.y + 4 - i * 5);
  await page.mouse.up();
  await expect.poll(() => readFileSync(file, "utf8")).not.toBe(before);
  await curve.getByRole("button", { name: `Key ${channel} at 12` }).click();
  await expect(curve.getByRole("button", { name: `Out tangent of ${channel} at 12` })).toBeVisible();
  await page.screenshot({ path: join(shots, "curve-editor.png") });
  await page.getByRole("button", { name: "Dope Sheet" }).click();

  // Add Curve… lists the rig's animatable channels the clip doesn't key.
  await page.getByRole("button", { name: "Curves menu" }).click();
  await page.getByRole("menuitem", { name: "Add Curve…" }).click();
  const options = page.getByRole("listbox", { name: "Channels" }).getByRole("option");
  await expect(options.first()).toBeVisible({ timeout: 10_000 });
  const added = (await options.first().textContent()) ?? "";
  expect(added).not.toBe(channel);
  await options.first().click();
  await expect.poll(() => readFileSync(file, "utf8")).toContain(`"${added}"`);

  // Preview a value for the wave's channel, see the render change, then Key it.
  await page.getByText(channel, { exact: true }).click();
  const value = page.getByRole("textbox", { name: "Value" });
  await expect(value).toBeVisible();
  await expect(value).not.toHaveValue("");
  const shown = await picture.getAttribute("src");
  await value.fill("80");
  await value.press("Enter");
  await expect(page.getByText("Value (not keyed)")).toBeVisible();
  await expect.poll(() => picture.getAttribute("src"), { timeout: 20_000 }).not.toBe(shown);
  const keyed = readFileSync(file, "utf8");
  await page.getByRole("button", { name: /^Key$/ }).click();
  await expect.poll(() => readFileSync(file, "utf8")).not.toBe(keyed);
  await expect(page.getByText("Value (not keyed)")).toHaveCount(0);
  await page.screenshot({ path: join(shots, "keyed-control.png") });

  await page.getByLabel("Timeline editor").click({ position: { x: 5, y: 5 } });
  await page.keyboard.press("Control+z");
  await expect.poll(() => readFileSync(file, "utf8")).toBe(keyed);
});

// M20 20.8: bone layers on the real engine. On an editable copy of the walk, a bone's rotation
// layer previews in the render, Key writes it, the Tracks group lists it, and Apply Layers bakes it
// into the bone's motion: the pose at the playhead is what the layer made it.
test("a_bone_layer_previews_keys_and_applies", async ({ page, engine }) => {
  const shots = join(REPO, "target/m20/20.8");
  mkdirSync(shots, { recursive: true });
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("mannequin.glb")).toBeVisible({ timeout: 30_000 });
  await files.getByRole("button", { name: "Show mannequin.glb's animations" }).click();
  await files.getByText("walk", { exact: true }).dblclick();
  await expect(page.getByRole("note")).toBeVisible({ timeout: 60_000 });
  await page.getByRole("note").getByRole("button", { name: "Create Editable Copy" }).click();
  await expect(page.getByRole("note")).toHaveCount(0, { timeout: 30_000 });
  const picture = page.getByRole("img", { name: "Animation viewport" }).locator("img").last();
  await expect(picture).toBeVisible({ timeout: 60_000 });
  const file = join(engine.dir, "assets/characters/walk.clip.ron");
  await expect.poll(() => existsSync(file)).toBe(true);

  // Step to frame 10 and pick the right upper arm.
  const scrub = page.getByRole("slider", { name: "Scrub" }).last();
  await page
    .getByLabel("Timeline editor")
    .last()
    .click({ position: { x: 5, y: 5 } });
  for (let i = 0; i < 10; i++) await page.keyboard.press("ArrowRight");
  await expect(scrub).toHaveAttribute("aria-valuenow", "10");
  await page.getByRole("tab", { name: "Skeleton Tree" }).last().click();
  await page.getByRole("tree", { name: "Skeleton Tree" }).getByRole("treeitem", { name: "upper_arm_r" }).click();
  const details = page.getByLabel("Bone upper_arm_r");
  await expect(details).toBeVisible();
  const rotation = details.locator("dd").nth(3);
  await expect(rotation).not.toHaveText("…");
  const before = (await rotation.textContent()) ?? "";

  // Preview a 40° turn, see the settled render change, then Key it as a layer.
  const shown = await settled(page, picture);
  const z = details.getByRole("textbox", { name: "Rotation Z" });
  await z.fill("40");
  await z.press("Enter");
  await expect(page.getByText("Layer (not keyed)")).toBeVisible();
  await expect.poll(() => settled(page, picture), { timeout: 30_000 }).not.toBe(shown);
  await page.screenshot({ path: join(shots, "layer-preview.png") });
  await page.getByRole("button", { name: /^Key$/ }).click();
  await expect.poll(() => readFileSync(file, "utf8")).toContain('"upper_arm_r.rotation.z"');
  await expect(page.getByText("Layer (not keyed)")).toHaveCount(0);
  const tracks = page.getByRole("grid", { name: "Track keys" });
  await expect(tracks.getByRole("gridcell", { name: /^upper_arm_r\.rotation\.z key at 10/ })).toBeVisible();
  await expect(z).toHaveValue("40", { timeout: 10_000 });
  await expect
    .poll(async () => (await rotation.textContent()) ?? "…", { timeout: 10_000 })
    .not.toMatch(new RegExp(`^(…|${before.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")})$`));
  const layered = (await rotation.textContent()) ?? "";
  await settled(page, picture);
  await page.screenshot({ path: join(shots, "layer-keyed.png") });

  // Apply Layers: the layer is gone from the file and the pose stays what the layer made it.
  await page.getByRole("button", { name: "Tracks menu" }).click();
  await page.getByRole("menuitem", { name: "Apply Layers" }).click();
  await expect.poll(() => readFileSync(file, "utf8")).not.toContain("layers");
  await expect(tracks.getByRole("gridcell")).toHaveCount(0);
  await expect(z).toHaveValue("0", { timeout: 10_000 });
  await expect(rotation).toHaveText(layered, { timeout: 10_000 });
  await settled(page, picture);
  await page.screenshot({ path: join(shots, "layers-applied.png") });

  await page
    .getByLabel("Timeline editor")
    .last()
    .click({ position: { x: 5, y: 5 } });
  await page.keyboard.press("Control+z");
  await expect.poll(() => readFileSync(file, "utf8")).toContain('"upper_arm_r.rotation.z"');
});

/** The viewport image once it stops changing (the settled frame, not a quick one). */
async function settled(page: Page, picture: Locator): Promise<string | null> {
  let last = await picture.getAttribute("src");
  for (;;) {
    await page.waitForTimeout(600);
    const now = await picture.getAttribute("src");
    if (now === last) return now;
    last = now;
  }
}
