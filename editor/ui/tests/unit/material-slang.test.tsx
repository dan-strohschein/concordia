// A Slang material in the material Details panel (M21 21.14a): the source file and the parameters
// its header declares, each with the material's override or the file's default, edited as overrides.
import { render, screen } from "@testing-library/react";
import { vi } from "vitest";

import { SlangRows } from "../../src/material/MaterialSettings";
import { slangParameters, withSlangParameter, type MaterialJson } from "../../src/material/model";

const wobble = (): MaterialJson => ({
  nodes: { surface: { Slab: { base_color: [1, 1, 1, 1] } } },
  root: "surface",
  alpha_mode: "Opaque",
  unlit: false,
  slang: {
    file: "wobble.slang",
    parameters: { tint: { Color: [0.1, 0.4, 0.9, 1] } },
    stand_in: { Matches: { tolerance: 0.02 } },
    module: {
      file: "materials/wobble.slang",
      code: "",
      header: {
        parameters: {
          amplitude: { default: { Float: 0.25 }, label: "Wobble", docs: "How far it sways.", min: 0, max: 0.5 },
          tint: { default: { Color: [0.9, 0.3, 0.1, 1] }, label: "Tint" },
          detail: { default: { Texture: "builtin:texture/white" } },
        },
        drives: ["surface.base_color"],
        per_frame: true,
        max_world_position_offset: 0.5,
      },
    },
  },
});

test("the reflected parameters carry their widgets, labels and values", () => {
  const slang = slangParameters(wobble());
  expect(slang?.file).toBe("wobble.slang");
  const byName = Object.fromEntries((slang?.parameters ?? []).map((p) => [p.field.name, p]));
  expect(byName["amplitude"]?.field.widget).toEqual({ kind: "number", integer: false, min: 0, max: 0.5 });
  expect(byName["amplitude"]?.field.label).toBe("Wobble");
  expect(byName["amplitude"]?.value).toBe(0.25);
  expect(byName["tint"]?.field.widget).toEqual({ kind: "color", alpha: true });
  expect(byName["tint"]?.value).toEqual([0.1, 0.4, 0.9, 1]);
  expect(byName["detail"]?.field.widget).toEqual({ kind: "asset" });
  expect(slangParameters({ ...wobble(), slang: null })).toBeUndefined();
});

test("an edit becomes an override of the parameter's kind", () => {
  const edited = withSlangParameter(wobble(), "amplitude", "Float", 0.4);
  const slang = edited["slang"] as { parameters: Record<string, unknown>; file: string };
  expect(slang.parameters).toEqual({ tint: { Color: [0.1, 0.4, 0.9, 1] }, amplitude: { Float: 0.4 } });
  expect(slang.file).toBe("wobble.slang");
});

test("the Slang group shows the source and a row per parameter", () => {
  render(<SlangRows material={wobble()} onLive={vi.fn()} onCommit={vi.fn()} />);
  expect(screen.getByText("wobble.slang")).toBeTruthy();
  for (const label of ["Wobble", "Tint", "detail"]) expect(screen.getAllByText(label).length).toBeGreaterThan(0);
});
