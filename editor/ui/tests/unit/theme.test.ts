// The Nightfall theme (ADR-0380): tokens, contrast and CSS variables (M18 18.1).
import { applyTheme, cssVariables } from "../../src/theme/applyTheme";
import { contrastRatio, relativeLuminance } from "../../src/theme/contrast";
import { DISTINCT_PAIRS, TEXT_PAIRS, colour, kind, node, pinType } from "../../src/theme/tokens";

test("relative_luminance_follows_wcag", () => {
  expect(relativeLuminance("#000000")).toBe(0);
  expect(relativeLuminance("#ffffff")).toBe(1);
  expect(relativeLuminance("#808080")).toBeCloseTo(0.2159, 4);
  expect(contrastRatio("#000000", "#ffffff")).toBeCloseTo(21, 5);
  expect(contrastRatio("#ffffff", "#000000")).toBeCloseTo(21, 5);
});

test("contrast_rejects_a_malformed_colour", () => {
  expect(() => relativeLuminance("cyan")).toThrow(/#rrggbb/);
  expect(() => relativeLuminance("#12345")).toThrow(/#rrggbb/);
});

test("every_text_pair_meets_wcag_aa", () => {
  expect(TEXT_PAIRS.length).toBeGreaterThan(10);
  for (const { text, ground, large } of TEXT_PAIRS) {
    const need = large ? 3 : 4.5;
    const ratio = contrastRatio(colour[text], colour[ground]);
    expect({ text, ground, ok: ratio >= need }).toEqual({ text, ground, ok: true });
  }
});

test("faint_is_never_body_text", () => {
  for (const { text, large } of TEXT_PAIRS) if (text === "faint") expect(large).toBe(true);
});

test("signals_differ_in_lightness_not_only_hue", () => {
  for (const [a, b] of DISTINCT_PAIRS) {
    const ratio = contrastRatio(colour[a], colour[b]);
    expect({ a, b, ok: ratio >= 1.5 }).toEqual({ a, b, ok: true });
  }
});

test("apply_theme_writes_every_token_as_a_variable", () => {
  const vars = cssVariables();
  expect(vars["--c-ion"]).toBe(colour.ion);
  expect(vars["--c-synapse"]).toBe(colour.synapse);
  expect(vars["--font-ui"]).toMatch(/Inter/);
  expect(vars["--size-base"]).toBe("13px");
  for (const name of Object.keys(colour)) expect(vars).toHaveProperty(`--c-${name}`);
  const root = document.createElement("div");
  applyTheme(root);
  for (const [name, value] of Object.entries(vars)) expect(root.style.getPropertyValue(name)).toBe(value);
  expect(root.style.colorScheme).toBe("dark");
});

// M18 18.6b: icon colours by kind (folders, scenes, materials…), apart from the signal colours.
test("kind_colours_stand_out_on_every_dock_surface", () => {
  for (const [name, hex] of Object.entries(kind)) {
    for (const ground of ["void", "hull", "deck"] as const) {
      const ratio = contrastRatio(hex, colour[ground]);
      expect(ratio, `${name} on ${ground}: ${ratio.toFixed(2)}`).toBeGreaterThanOrEqual(3);
    }
  }
});

test("kind_colours_are_not_the_crew_or_signal_colours", () => {
  const reserved = new Set(
    (["ion", "synapse", "pulse", "amber", "plasma", "cobalt"] as const).map((c) => colour[c].toLowerCase()),
  );
  for (const hex of Object.values(kind)) expect(reserved.has(hex.toLowerCase())).toBe(false);
  expect(new Set(Object.values(kind)).size).toBe(Object.keys(kind).length);
  expect(cssVariables()["--k-folder"]).toBe(kind.folder);
});

test("graph_node_families_and_pin_types_are_distinct_and_readable_on_a_node", () => {
  const reserved = new Set(
    (["ion", "synapse", "pulse", "amber", "plasma", "cobalt"] as const).map((c) => colour[c].toLowerCase()),
  );
  const families = Object.values(node).map((hex) => hex.toLowerCase());
  const types = Object.values(pinType).map((hex) => hex.toLowerCase());
  for (const hex of [...families, ...types]) expect(reserved.has(hex)).toBe(false);
  expect(new Set(types).size).toBe(types.length);
  // A pin ring sits on the graph ground and the deck: every type colour stands out on both.
  for (const hex of types) {
    expect(contrastRatio(hex, colour.void)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(hex, colour.deck)).toBeGreaterThanOrEqual(3);
  }
  expect(new Set(families).size).toBe(families.length);
  // A family colour is the node's title text on the deck.
  for (const hex of families) expect(contrastRatio(hex, colour.deck)).toBeGreaterThanOrEqual(4.5);
  expect(cssVariables()["--n-math"]).toBe(node.math);
  expect(cssVariables()["--t-entity"]).toBe(pinType.entity);
});
