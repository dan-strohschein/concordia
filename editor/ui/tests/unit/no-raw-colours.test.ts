// Colour comes only from the theme (ADR-0380): no colour literal in a component (M18 18.1).
// Each area turns on when its M18 restyle step lands (18.5–18.9); the gate needs every area on.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

import { colourLiterals } from "../../src/theme/literals";

const SRC = join(__dirname, "../../src");

/** Source areas (folders, and files at the top of src), with whether their restyle has landed. */
const AREAS: Record<string, boolean> = {
  anim: true,
  animgraph: true,
  behavior: true,
  theme: true,
  icons: true,
  ui: true,
  bench: true,
  engine: true,
  workspace: true,
  sound: true,
  "main.tsx": true,
  activity: true,
  code: true,
  files: true,
  fracture: true,
  garment: true,
  graph: true,
  export: true,
  import: true,
  inspector: true,
  material: true,
  network: true,
  outliner: true,
  output: true,
  questions: true,
  shell: true,
  studio: true,
  viewport: true,
};

/** Areas exempt for good: the theme owns the values; generated types are the engine's. */
const EXEMPT = new Set(["theme", "api"]);

function files(path: string): string[] {
  if (!statSync(path).isDirectory()) return [path];
  return readdirSync(path).flatMap((name) => {
    const child = join(path, name);
    if (statSync(child).isDirectory()) return files(child);
    return /\.(tsx?|css)$/.test(name) ? [child] : [];
  });
}

test("colour_literals_finds_hex_rgb_and_hsl", () => {
  const found = colourLiterals('a = "#1b1b1b"; b = { color: "#f88" }\nc = "rgb(1, 2, 3)"; d = "hsl(10 20% 30%)"');
  expect(found.map((f) => [f.line, f.text])).toEqual([
    [1, "#1b1b1b"],
    [1, "#f88"],
    [2, "rgb(1, 2, 3)"],
    [2, "hsl(10 20% 30%)"],
  ]);
});

test("colour_literals_ignores_ids_and_anchors", () => {
  expect(colourLiterals('href="#artboard-main"; x = "#12"; "#dead-beef"; y = "#abc_def"; z = "#12345"')).toEqual([]);
});

// A colour built from data (an engine legend's colours) is not a literal; a fixed one still is.
test("colour_literals_ignore_colours_built_from_data", () => {
  expect(colourLiterals('x = `rgb(${parts.join(" ")})`')).toEqual([]);
  expect(colourLiterals("x = `rgb(1 2 ${a})`").map((f) => f.text)).toEqual(["rgb(1 2 ${a})"]);
});

// M18 gate, item 1: every area's restyle has landed, so every check is on (no todo left).
test("every_area_is_on", () => {
  expect(Object.entries(AREAS).filter(([, on]) => !on)).toEqual([]);
});

test("every_area_is_listed", () => {
  const missing = readdirSync(SRC).filter((d) => !EXEMPT.has(d) && !(d in AREAS));
  expect(missing).toEqual([]);
});

for (const [area, on] of Object.entries(AREAS)) {
  if (EXEMPT.has(area)) continue;
  const name = `no_colour_literals_outside_the_theme: ${area}`;
  if (!on) {
    test.todo(name);
    continue;
  }
  test(name, () => {
    const hits = files(join(SRC, area)).flatMap((path) =>
      colourLiterals(readFileSync(path, "utf8")).map((f) => `${relative(SRC, path)}:${f.line} ${f.text}`),
    );
    expect(hits).toEqual([]);
  });
}
