// The material tab end to end (M18 18.24, ADR-0385): double-clicking a material opens it beside a
// rendered preview; a slider changes the preview while it moves and saves once when let go; one
// engine undo restores the file.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { expect, test } from "./engine";

const PATH = "materials/clay.material.ron";
const TEXT = `(
    nodes: {
        "surface": Slab((
            base_color: (0.7, 0.45, 0.3, 1.0),
            roughness: 0.8,
        )),
    },
    root: "surface",
)
`;

test("a_material_opens_in_its_tab_and_a_slider_previews_saves_and_undoes", async ({ page, engine }) => {
  mkdirSync(join(engine.dir, "materials"), { recursive: true });
  writeFileSync(join(engine.dir, PATH), TEXT);
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("clay.material.ron", { exact: true })).toBeVisible({ timeout: 20_000 });
  await files.getByText("clay.material.ron", { exact: true }).dblclick();
  await expect(page.getByRole("tab", { name: "clay", selected: true })).toBeVisible();

  const picture = page.getByRole("img", { name: "Material preview" }).locator("img");
  await expect(picture).toBeVisible({ timeout: 60_000 });
  const before = await picture.getAttribute("src");

  const roughness = page.getByRole("slider", { name: "Roughness" });
  await expect(roughness).toHaveValue("0.8");
  await roughness.focus();
  for (let i = 0; i < 300; i++) await page.keyboard.press("ArrowLeft");
  await expect.poll(() => picture.getAttribute("src"), { timeout: 20_000 }).not.toBe(before);
  await expect
    .poll(() => readFileSync(join(engine.dir, PATH), "utf8"), { timeout: 10_000 })
    .toContain("roughness: 0.5");

  await engine.agent.call("txn.undo", { actor: "human:local" });
  await expect.poll(() => readFileSync(join(engine.dir, PATH), "utf8")).toBe(TEXT);
  await expect(roughness).toHaveValue("0.8", { timeout: 10_000 });
});

test("the_file_button_puts_a_project_image_in_a_texture_slot", async ({ page, engine }) => {
  mkdirSync(join(engine.dir, "materials"), { recursive: true });
  writeFileSync(join(engine.dir, PATH), TEXT);
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("clay.material.ron", { exact: true })).toBeVisible({ timeout: 20_000 });
  await files.getByText("clay.material.ron", { exact: true }).dblclick();
  await page.getByRole("button", { name: "Choose Base Color Texture" }).click();
  await page.getByRole("option", { name: "assets/sky.hdr" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect
    .poll(() => readFileSync(join(engine.dir, PATH), "utf8"), { timeout: 10_000 })
    .toMatch(/base_color_texture: Some\(/);
  const tab = page.getByLabel(`Material: ${PATH}`);
  await expect(tab.getByLabel("Base Color Texture", { exact: true })).toHaveValue(/^asset:/);
});
