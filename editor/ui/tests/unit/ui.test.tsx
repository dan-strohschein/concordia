// The building blocks every screen is rebuilt from (ADR-0380; M18 18.2).
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { fireEvent, render, screen } from "@testing-library/react";
import { vi } from "vitest";

import { RoleBadge } from "../../src/studio/RoleBadge";
import { Badge } from "../../src/ui/Badge";
import { Button } from "../../src/ui/Button";
import { Dialog } from "../../src/ui/Dialog";
import { DockHeader } from "../../src/ui/DockHeader";
import { DraftField } from "../../src/ui/Field";
import { IconButton } from "../../src/ui/IconButton";
import { Tabs } from "../../src/ui/Tabs";

const css = readFileSync(join(__dirname, "../../src/ui/effects.css"), "utf8");

test("buttons_mark_their_effect", () => {
  render(
    <>
      <Button onClick={() => {}}>Plain</Button>
      <Button variant="primary" onClick={() => {}}>
        Approve
      </Button>
      <Button variant="danger" onClick={() => {}}>
        Reject
      </Button>
      <Button agent onClick={() => {}}>
        Agent
      </Button>
    </>,
  );
  expect(screen.getByRole("button", { name: "Plain" }).dataset["effect"]).toBe("edge");
  expect(screen.getByRole("button", { name: "Approve" }).dataset["effect"]).toBe("edge sweep");
  expect(screen.getByRole("button", { name: "Reject" }).dataset["variant"]).toBe("danger");
  const agent = screen.getByRole("button", { name: "Agent" });
  expect(agent.dataset["agent"]).toBe("true");
  expect(agent.dataset["effect"]).toBe("glow");
});

test("a_disabled_button_does_nothing", () => {
  const click = vi.fn();
  render(
    <Button disabled onClick={click}>
      Save
    </Button>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  expect(click).not.toHaveBeenCalled();
});

test("icon_button_requires_a_label", () => {
  const click = vi.fn();
  render(<IconButton icon="play" label="Play" onClick={click} />);
  const button = screen.getByRole("button", { name: "Play" });
  expect(button.getAttribute("title")).toBe("Play");
  fireEvent.click(button);
  expect(click).toHaveBeenCalledOnce();
  // @ts-expect-error: an icon button without a label has no accessible name.
  void (<IconButton icon="play" onClick={click} />);
});

test("icon_button_shows_pressed_state", () => {
  render(<IconButton icon="view" label="Grid" pressed onClick={() => {}} />);
  expect(screen.getByRole("button", { name: "Grid" }).getAttribute("aria-pressed")).toBe("true");
});

test("focus_ring_shows_on_keyboard_focus_only", () => {
  expect(css).toMatch(/:focus-visible\s*\{[^}]*outline:\s*2px solid var\(--c-ion\)/);
  expect(css).not.toMatch(/:focus\s*[{,]/);
});

test("every_effect_has_a_rule", () => {
  for (const effect of ["edge", "lock", "sweep", "glow"]) expect(css).toContain(`[data-effect~="${effect}"]`);
  expect(css).toContain('[data-agent="true"]');
});

test("motion_stops_under_reduced_motion", () => {
  const reduce = /@media \(prefers-reduced-motion: reduce\)\s*\{([\s\S]*?)\}\s*\}/.exec(css)?.[1] ?? "";
  for (const selector of ["[data-effect]", "[data-effect]::before", "[data-effect]::after", "[data-presence]"]) {
    expect(reduce).toContain(selector);
  }
  expect(reduce).toMatch(/animation:\s*none/);
  expect(reduce).toMatch(/transition:\s*none/);
});

test("no_colour_or_motion_literals_in_effects", () => {
  expect(css).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
  expect(css).not.toMatch(/\d+ms/);
});

test("tabs_select_close_and_follow_the_arrow_keys", () => {
  const activate = vi.fn();
  const close = vi.fn();
  render(
    <Tabs
      label="Bottom panel"
      tabs={[
        { id: "output", label: "Output" },
        { id: "graph", label: "rockslide.graph", icon: "graph", closable: true, agent: true },
      ]}
      active="output"
      onActivate={activate}
      onClose={close}
    />,
  );
  expect(screen.getByRole("tablist", { name: "Bottom panel" })).toBeTruthy();
  const output = screen.getByRole("tab", { name: "Output" });
  expect(output.getAttribute("aria-selected")).toBe("true");
  expect(screen.getByRole("tab", { name: /rockslide/ }).getAttribute("aria-selected")).toBe("false");
  fireEvent.click(screen.getByRole("tab", { name: /rockslide/ }));
  expect(activate).toHaveBeenLastCalledWith("graph");
  fireEvent.keyDown(output, { key: "ArrowRight" });
  expect(activate).toHaveBeenLastCalledWith("graph");
  expect(screen.queryByRole("button", { name: "Close Output" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Close rockslide.graph" }));
  expect(close).toHaveBeenCalledWith("graph");
  expect(screen.getByRole("tab", { name: /rockslide/ }).querySelector("[data-presence]")).not.toBeNull();
});

test("dock_header_names_its_dock", () => {
  render(
    <DockHeader title="Inspector" icon="inspect">
      <span>3</span>
    </DockHeader>,
  );
  expect(screen.getByRole("heading", { name: "Inspector" })).toBeTruthy();
  expect(screen.getByText("3")).toBeTruthy();
});

test("badge_takes_its_colour_as_a_variable", () => {
  render(<Badge colour="#A78BFA">level-designer</Badge>);
  expect(screen.getByText("level-designer").style.getPropertyValue("--badge")).toBe("#A78BFA");
  render(<Badge colour="url(evil)">x</Badge>);
  expect(screen.getByText("x").style.getPropertyValue("--badge")).toBe("");
});

test("role_badge_marks_agents_only", () => {
  render(
    <>
      <RoleBadge actor="agent:artist" color="#FF8FD1" />
      <RoleBadge actor="human:local" color={undefined} />
    </>,
  );
  const agent = screen.getByLabelText("role artist");
  expect(agent.textContent).toBe("agent:artist");
  expect(agent.style.getPropertyValue("--badge")).toBe("#FF8FD1");
  expect(screen.getByText("human:local").getAttribute("aria-label")).toBeNull();
});

test("draft_field_commits_once_per_gesture", () => {
  const commit = vi.fn();
  const { rerender } = render(<DraftField label="Speed" shown="1" parse={Number} onCommit={commit} />);
  const box = screen.getByRole("textbox", { name: "Speed" });
  fireEvent.change(box, { target: { value: "2" } });
  expect(commit).not.toHaveBeenCalled();
  fireEvent.keyDown(box, { key: "Enter" });
  expect(commit).toHaveBeenCalledWith(2);
  rerender(<DraftField label="Speed" shown="2" parse={Number} onCommit={commit} />);
  fireEvent.change(box, { target: { value: "9" } });
  fireEvent.keyDown(box, { key: "Escape" });
  expect((box as HTMLInputElement).value).toBe("2");
  fireEvent.blur(box);
  expect(commit).toHaveBeenCalledTimes(1);
});

test("dialog_is_modal_and_escape_cancels", () => {
  const cancel = vi.fn();
  render(
    <Dialog label="Unsaved changes" onCancel={cancel} actions={<Button onClick={cancel}>Cancel</Button>}>
      <p>Save?</p>
    </Dialog>,
  );
  const dialog = screen.getByRole("dialog", { name: "Unsaved changes" });
  expect(dialog.getAttribute("aria-modal")).toBe("true");
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(cancel).toHaveBeenCalledOnce();
});

// M18 18.5b: tabs reorder by drag or Ctrl+Shift+arrow, when the strip allows it.
test("tabs_move_by_drag_and_by_keyboard", () => {
  const move = vi.fn();
  const tabs = [
    { id: "scene", label: "Scene" },
    { id: "a", label: "A", closable: true },
    { id: "b", label: "B", closable: true },
  ];
  render(<Tabs label="Work" tabs={tabs} active="b" onActivate={() => {}} onMove={move} />);
  const tab = (name: string) => screen.getByRole("tab", { name });
  const data = new Map<string, string>();
  const dataTransfer = {
    setData: (k: string, v: string) => data.set(k, v),
    getData: (k: string) => data.get(k) ?? "",
    types: ["application/x-concordia-tab"],
    effectAllowed: "move",
    dropEffect: "move",
  };
  expect(tab("Scene").getAttribute("draggable")).toBe("false");
  expect(tab("B").getAttribute("draggable")).toBe("true");
  fireEvent.dragStart(tab("B"), { dataTransfer });
  fireEvent.dragOver(tab("A"), { dataTransfer });
  fireEvent.drop(tab("A"), { dataTransfer });
  expect(move).toHaveBeenLastCalledWith("b", 1);
  fireEvent.keyDown(tab("A"), { key: "ArrowRight", ctrlKey: true, shiftKey: true });
  expect(move).toHaveBeenLastCalledWith("a", 2);
  // Without onMove nothing is draggable.
  render(<Tabs label="Other" tabs={tabs} active="b" onActivate={() => {}} />);
  expect(screen.getAllByRole("tab", { name: "B" })[1]?.getAttribute("draggable")).toBe("false");
});

// M18 18.6b: dock headers are a raised strip, so each dock reads as a titled panel.
test("dock_headers_sit_on_the_deck_surface", () => {
  const css = readFileSync(join(__dirname, "../../src/ui/blocks.css"), "utf8");
  const rule = css.slice(css.indexOf(".cn-dock-header {"), css.indexOf("}", css.indexOf(".cn-dock-header {")));
  expect(rule).toMatch(/background: .*var\(--c-deck\)/);
});
