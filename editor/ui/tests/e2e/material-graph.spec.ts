// The material's layer graph end to end (M18 18.25, ADR-0385): Edit in Graph opens the graph tab;
// a new layer blended into the output saves once it is wired in, and the material tab follows.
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

test("edit_in_graph_blends_a_new_layer_into_the_output", async ({ page, engine }) => {
  mkdirSync(join(engine.dir, "materials"), { recursive: true });
  writeFileSync(join(engine.dir, PATH), TEXT);
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await expect(files.getByText("clay.material.ron", { exact: true })).toBeVisible({ timeout: 20_000 });
  await files.getByText("clay.material.ron", { exact: true }).dblclick();
  await page.getByRole("button", { name: "Edit in Graph" }).click();
  await expect(page.getByRole("tab", { name: "clay graph", selected: true })).toBeVisible();

  const graph = page.getByLabel(`Material graph: ${PATH}`);
  const picture = graph.getByRole("img", { name: "Material preview" }).locator("img");
  await expect(picture).toBeVisible({ timeout: 60_000 });
  const before = await picture.getAttribute("src");
  const pin = (card: string, id: string) =>
    graph.locator(`[data-testid="material-card-${card}"] [data-handleid="${id}"]`);

  await graph.getByRole("option", { name: "Layer" }).click();
  await graph.getByRole("option", { name: "Blend" }).click();
  await expect(graph.getByRole("alert")).toContainText("needs its a input");
  await pin("layer", "out").dragTo(pin("blend", "a"));
  await pin("surface", "out").dragTo(pin("blend", "b"));
  await expect(graph.getByRole("alert")).toContainText('"blend" isn\'t connected');
  expect(readFileSync(join(engine.dir, PATH), "utf8")).toBe(TEXT);
  await pin("blend", "out").dragTo(pin("output:", "surface"));

  await expect(graph.getByRole("alert")).toHaveCount(0);
  await expect.poll(() => readFileSync(join(engine.dir, PATH), "utf8"), { timeout: 10_000 }).toContain('root: "blend"');
  await expect.poll(() => picture.getAttribute("src"), { timeout: 20_000 }).not.toBe(before);

  // The material tab follows: its layer picker now lists both layers.
  await page.getByRole("tab", { name: "clay", exact: true }).click();
  await expect(page.getByRole("combobox", { name: "Layer" }).locator("option")).toHaveText(["layer", "surface"]);
});
