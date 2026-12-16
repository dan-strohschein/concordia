// Garment weight painting end to end (M8 8.10c). An agent wears one of the fixture mannequin's
// skinned parts (the tallest) as a garment (asset.import, prefab.instantiate, cloth.create, WornGarment); in
// the editor the Garment paint panel frees all of it, then one brush stroke paints a region's max distance
// back to 0. In play the painted vertices follow the skin exactly while the rest moves as cloth.
// The part is closed boxes, rigid under the solver's inextensible links: a box pinned at three corners,
// or on its top face's diagonal (over its centre), hangs still. So the stroke pins only the pelvis's
// top-front corner it aims at (and its mirror image): the pelvis hangs from that edge, off balance.
import { cpSync, mkdirSync } from "node:fs";
import { join } from "node:path";

import type { Page } from "@playwright/test";

import { project, type Vec3, type View } from "../../src/viewport/camera";
import { REPO, expect, test, type Engine } from "./engine";

test.use({ sections: '[anim]\n\n[cloth]\nbackend = "cpu"\n' });

const AGENT = "agent:test#1";
const GARMENT = "garments/part.garment.ron";
const FREE = 0.25;

interface Vertices {
  positions: Vec3[];
  skinned: Vec3[];
  values: number[];
}

/** The mannequin in a new scene, its tallest skinned part worn as a garment; returns that part's id and name. */
async function dress(engine: Engine): Promise<{ id: string; name: string }> {
  const models = join(engine.dir, "assets/models");
  mkdirSync(models, { recursive: true });
  for (const f of ["character.fbx", "character.fbx.import.ron"]) {
    cpSync(join(REPO, "tests/fixtures/character", f), join(models, f));
  }
  const call = <T>(method: string, params: Record<string, unknown>) => engine.agent.call<T>(method, params);
  const model = await call<{ id: string }>("asset.import", { path: "assets/models/character.fbx", actor: AGENT });
  await call("scene.new", { path: "scenes/dressed.scene.ron", name: "Dressed", actor: AGENT });
  const made = await call<{ entities: string[] }>("prefab.instantiate", { asset: `asset:${model.id}`, actor: AGENT });
  const parts: { id: string; name: string; mesh: string }[] = [];
  for (const id of made.entities) {
    const c = (await call<{ components: Record<string, unknown> }>("entity.get", { id })).components;
    const mesh = (c["MeshRenderer"] as { mesh?: string } | undefined)?.mesh;
    if (c["Skinned"] !== undefined && mesh !== undefined) parts.push({ id, name: String(c["Name"] ?? id), mesh });
  }
  // Wear each part in turn and keep the tallest, so painting part of it leaves much of it free.
  let part: { id: string; name: string; height: number } | undefined;
  for (const [i, p] of parts.entries()) {
    const path = `garments/part-${i}.garment.ron`;
    await call("cloth.create", { mesh: p.mesh, path, triangles: 200, actor: AGENT });
    await call("component.set", {
      entity: p.id,
      component: "WornGarment",
      value: { garment: path, proxies: null },
      actor: AGENT,
    });
    const ys = (await vertices(engine, p.id, "edit")).positions.map((q) => q[1]);
    const height = Math.max(...ys) - Math.min(...ys);
    await call("component.remove", { entity: p.id, component: "WornGarment", actor: AGENT });
    if (part === undefined || height > part.height) part = { id: p.id, name: p.name, height };
  }
  if (part === undefined) throw new Error("the mannequin has no skinned parts");
  await call("cloth.create", {
    mesh: parts.find((p) => p.id === part.id)?.mesh,
    path: GARMENT,
    triangles: 200,
    actor: AGENT,
  });
  await call("component.set", {
    entity: part.id,
    component: "WornGarment",
    value: { garment: GARMENT, proxies: null },
    actor: AGENT,
  });
  return part;
}

const vertices = (engine: Engine, entity: string, world: "edit" | "play") =>
  engine.agent.call<Vertices>("cloth.vertices", { entity, world, map: "max_distance" });

const distance = (a: Vec3, b: Vec3) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);

/** The pixel (in the viewport slot) of the garment's vertex nearest the eye, and the slot's box. */
async function aim(page: Page, engine: Engine, entity: string) {
  const slot = await page.getByTestId("viewport").boundingBox();
  if (slot === null) throw new Error("no viewport");
  const { view } = await engine.agent.call<{ view: View }>("viewport.navigate", {});
  const { positions } = await vertices(engine, entity, "edit");
  const nearest = [...positions].sort((a, b) => distance(a, view.eye) - distance(b, view.eye))[0];
  if (nearest === undefined) throw new Error("no vertices");
  const px = project(view, nearest, slot.width, slot.height);
  if (px === undefined) throw new Error(`the garment is out of view: ${JSON.stringify(view)}`);
  return { x: slot.x + px[0], y: slot.y + px[1] };
}

test("paint_max_distance_and_play_the_painted_region_stays_skinned", async ({ page, engine }) => {
  const part = await dress(engine);
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const viewport = page.getByTestId("viewport");
  await expect(page.getByRole("img", { name: "Viewport" })).toBeVisible({ timeout: 20_000 });
  await page.getByRole("treeitem", { name: part.name, exact: true }).click();
  const panel = page.getByRole("region", { name: "Garment paint" });
  await expect(panel).toBeVisible();
  await expect(panel.getByTestId("paint-legend")).toContainText("(skinned)");

  // Free the whole garment, then paint a region back to skinned.
  await panel.getByLabel("Value", { exact: true }).fill(String(FREE));
  await panel.getByRole("button", { name: "Fill all" }).click();
  await expect.poll(async () => (await vertices(engine, part.id, "edit")).values.every((v) => v === FREE)).toBe(true);
  await panel.getByLabel("Value", { exact: true }).fill("0");
  // Under the mannequin's 0.14 m between corners: one corner per dab.
  await panel.getByLabel("Radius", { exact: true }).fill("0.05");
  // A constant falloff paints every vertex under the brush to exactly 0 (a smooth one only at its centre).
  await panel.getByLabel("Falloff").selectOption("Constant");
  // Zoom towards the mannequin (the camera orbits a point 1 m up), then stroke across it.
  const box = await viewport.boundingBox();
  if (box === null) throw new Error("no viewport");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  for (let i = 0; i < 8; i++) await page.mouse.wheel(0, -100);
  // The page's zooms reach the engine one at a time: aim once the camera has stopped moving.
  const camera = async () => JSON.stringify((await engine.agent.call<{ view: View }>("viewport.navigate", {})).view);
  let last = "";
  await expect
    .poll(async () => {
      const now = await camera();
      const still = now === last;
      last = now;
      return still;
    })
    .toBe(true);
  const at = await aim(page, engine, part.id);
  // The press always dabs (later moves may be skipped while a dab is in flight), so it lands on the
  // aimed corner; the stroke then runs left across the pelvis's front face, far from its other corners.
  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
  for (let k = 1; k <= 5; k++) await page.mouse.move(at.x - k, at.y);
  await page.mouse.up();

  await expect
    .poll(async () => (await vertices(engine, part.id, "edit")).values.filter((v) => v === 0).length)
    .toBeGreaterThan(0);
  const painted = (await vertices(engine, part.id, "edit")).values;
  const skinned = painted.flatMap((v, i) => (v === 0 ? [i] : []));
  expect(
    painted.some((v) => v === FREE),
    "the rest stays free",
  ).toBe(true);
  // One stroke is one committed edit (its commit lands after the dabs).
  const strokes = async () => {
    const history = await engine.agent.call<{ entries: { label: string; actor: string; kind: string }[] }>(
      "txn.history",
      {},
    );
    return history.entries.filter((e) => e.label === "paint max_distance").map((e) => `${e.kind} ${e.actor}`);
  };
  await expect.poll(strokes).toEqual(["commit human:local"]);

  // Play: the painted vertices follow the skin; the rest is cloth.
  await page.getByTitle("Play").click();
  await expect
    .poll(
      async () => {
        // Until the click's sim.play lands there is no play world: not moved yet.
        const v = await vertices(engine, part.id, "play").catch(() => undefined);
        return v === undefined ? 0 : Math.max(...v.positions.map((p, i) => distance(p, v.skinned[i] ?? p)));
      },
      { timeout: 20_000 },
    )
    .toBeGreaterThan(0.01);
  const played = await vertices(engine, part.id, "play");
  for (const i of skinned) {
    const [p, s] = [played.positions[i], played.skinned[i]];
    if (p === undefined || s === undefined) throw new Error(`vertex ${i} is missing`);
    expect(distance(p, s), `painted vertex ${i} follows the skin`).toBeLessThan(1e-3);
  }
  await page.getByTitle("Stop").click();
});
