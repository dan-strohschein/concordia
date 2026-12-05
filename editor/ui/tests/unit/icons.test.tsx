// One icon wrapper over Phosphor (ADR-0380): Light for tools, Duotone for agent things (M18 18.1).
import { render } from "@testing-library/react";

import { Icon, ICON_NAMES } from "../../src/icons/Icon";

test("an_unlabelled_icon_is_decorative", () => {
  const { container } = render(<Icon name="play" />);
  const svg = container.querySelector("svg");
  expect(svg).not.toBeNull();
  expect(svg?.getAttribute("aria-hidden")).toBe("true");
  expect(svg?.getAttribute("role")).toBeNull();
});

test("a_labelled_icon_is_an_image", () => {
  const { getByRole } = render(<Icon name="agent" label="Agent working" />);
  expect(getByRole("img", { name: "Agent working" })).toBeTruthy();
});

test("agent_icons_use_the_duotone_weight", () => {
  const tool = render(<Icon name="entity" />).container.querySelector("svg");
  const agent = render(<Icon name="entity" agent />).container.querySelector("svg");
  // Duotone draws a translucent fill layer that Light lacks.
  expect(agent?.innerHTML).not.toBe(tool?.innerHTML);
  expect(agent?.querySelector("[opacity]")).not.toBeNull();
});

test("sizes_default_to_the_tool_size", () => {
  const svg = render(<Icon name="folder" />).container.querySelector("svg");
  expect(svg?.getAttribute("width")).toBe("16");
  expect(
    render(<Icon name="folder" size={28} />)
      .container.querySelector("svg")
      ?.getAttribute("width"),
  ).toBe("28");
});

test("every_name_renders", () => {
  for (const name of ICON_NAMES) expect(render(<Icon name={name} />).container.querySelector("svg")).not.toBeNull();
});
