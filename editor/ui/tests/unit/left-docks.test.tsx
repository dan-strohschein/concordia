// The left docks in Nightfall (ADR-0380; M18 18.6): Outliner and FileSystem rows, icons, agent dots.
import { act, render, screen, waitFor } from "@testing-library/react";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { FileSystem } from "../../src/files/FileSystem";
import { Outliner } from "../../src/outliner/Outliner";
import { FakeEngine, oneEntity } from "./support/engine";

const listing = {
  files: [
    { path: "models/tree.gltf", kind: "model", size: 99, asset: null, importer: "gltf" },
    { path: "scenes/stack.scene.ron", kind: "scene", size: 50, asset: null, importer: null },
    { path: "graphs/rockslide.graph.ron", kind: "other", size: 5, asset: null, importer: null },
    { path: "textures/bark.png", kind: "image", size: 5, asset: "a", importer: "image" },
  ],
};

async function files() {
  const engine = new FakeEngine({ ...oneEntity({ translation: [0, 0, 0] }), "project.files": () => listing });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<FileSystem session={session} onOpenScene={() => {}} selected="scenes/stack.scene.ron" />);
  await screen.findByRole("treeitem", { name: "stack.scene.ron" });
}

const iconOf = (el: HTMLElement) => el.querySelector("[data-icon]")?.getAttribute("data-icon");

test("file_rows_use_theme_icons_not_emoji", async () => {
  await files();
  const tree = screen.getByRole("tree", { name: "Project files" });
  expect(tree.textContent).not.toMatch(/\p{Extended_Pictographic}/u);
  expect(iconOf(screen.getByRole("treeitem", { name: "stack.scene.ron" }))).toBe("scene");
  expect(iconOf(screen.getByRole("treeitem", { name: "rockslide.graph.ron" }))).toBe("graph");
  expect(iconOf(screen.getByRole("treeitem", { name: "bark.png" }))).toBe("image");
  expect(iconOf(screen.getByRole("treeitem", { name: "tree.gltf" }))).toBe("entity");
});

test("file_rows_lock_on_hover_and_mark_the_selection", async () => {
  await files();
  const row = screen.getByRole("treeitem", { name: "stack.scene.ron" }).firstElementChild as HTMLElement;
  expect(row.getAttribute("data-effect")).toBe("lock");
  expect(row.getAttribute("data-selected")).toBe("true");
  const other = screen.getByRole("treeitem", { name: "bark.png" }).firstElementChild as HTMLElement;
  expect(other.getAttribute("data-selected")).toBe("false");
  expect(screen.getByRole("button", { name: "Import tree.gltf" }).className).toContain("cn-btn");
});

async function outliner() {
  const engine = new FakeEngine(oneEntity({ translation: [0, 0, 0] }));
  const session = await EditorSession.open(new EngineClient(engine));
  render(<Outliner session={session} selected="e1" onSelect={() => {}} />);
  const item = await screen.findByRole("treeitem", { name: /Crate/ });
  return { engine, item };
}

test("outliner_rows_lock_on_hover_and_show_entity_icons", async () => {
  const { item } = await outliner();
  const row = item.firstElementChild as HTMLElement;
  expect(row.getAttribute("data-effect")).toBe("lock");
  expect(row.getAttribute("data-selected")).toBe("true");
  expect(iconOf(item)).toBe("entity");
});

test("entities_an_agent_touched_show_the_agent_dot", async () => {
  const { engine, item } = await outliner();
  expect(item.querySelector("[data-presence]")).toBeNull();
  await act(async () => {
    engine.event({ topic: "edit", actor: "human:local", entities: ["e1"] });
    await new Promise((r) => setTimeout(r, 10));
  });
  expect(item.querySelector("[data-presence]")).toBeNull();
  await act(async () => {
    engine.event({ topic: "edit", actor: "agent:level-designer#1", entities: ["e1"] });
    await new Promise((r) => setTimeout(r, 10));
  });
  await waitFor(() =>
    expect(screen.getByRole("treeitem", { name: /Crate/ }).querySelector("[data-presence]")).not.toBeNull(),
  );
  // The dot is decoration: it must not change the row's name, which scripts and tests find it by.
  const dot = screen.getByRole("treeitem", { name: /Crate/ }).querySelector("[data-presence]");
  expect(dot?.getAttribute("aria-hidden")).toBe("true");
});

// M18 18.6b: icons take their kind's colour.
test("file_and_entity_icons_are_coloured_by_kind", async () => {
  await files();
  const tint = (name: string) =>
    (screen.getByRole("treeitem", { name }).querySelector("[data-kind]") as HTMLElement | null)?.style.color;
  expect(tint("stack.scene.ron")).toBe("var(--k-scene)");
  expect(tint("rockslide.graph.ron")).toBe("var(--k-graph)");
  expect(tint("bark.png")).toBe("var(--k-image)");
  expect(tint("tree.gltf")).toBe("var(--k-model)");
  const folderRow = screen.getByText("textures").closest(".cn-row") as HTMLElement;
  expect((folderRow.querySelector("[data-kind='folder']") as HTMLElement).style.color).toBe("var(--k-folder)");
});
