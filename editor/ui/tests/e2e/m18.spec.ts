// The M18 gate (Nightfall, ADR-0380/0381), end to end against a headless engine: graphs open as
// workspace tabs, the scene tab draws again when it returns, an agent's edit marks its tab, and a
// card moved on the board tab updates the task as the human.
import { expect, test } from "./engine";

test.use({ studio: true });

const PATH = "graphs/gate.graph.ron";
const node = (n: number) => `0193b0f2-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;

test("m18_graph_tabs_scene_redraw_agent_dot_and_board_move", async ({ page, engine }) => {
  await engine.agent.call("graph.apply", {
    path: PATH,
    kind: "Event",
    actor: "agent:test#1",
    edits: [{ AddNode: { id: node(1), op: "event.on_tick", at: [0, 0] } }],
  });
  test.setTimeout(120_000);
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  // By alt text, not role: the image stays in the page (hidden) while another tab shows.
  const viewport = page.locator("img[alt='Viewport']");
  await expect(viewport).toBeVisible({ timeout: 20_000 });

  // 1. Double-clicking a .graph.ron opens it as a tab.
  await page.getByRole("tree", { name: "Project files" }).getByText("gate.graph.ron", { exact: true }).dblclick();
  const graphTab = page.getByRole("tab", { name: "gate.graph" });
  await expect(graphTab).toHaveAttribute("aria-selected", "true");
  await expect(page.getByTestId(`graph-node-${node(1)}`)).toBeVisible();

  // 2. Back on the scene tab the viewport shows a new frame (the scene changed while it was hidden).
  const before = await viewport.getAttribute("src");
  const ground = (await engine.idsByName())["Ground"];
  await engine.agent.call("component.patch", {
    entity: ground,
    component: "Transform",
    patch: { translation: [0, -2, 0] },
  });
  await page.getByRole("tab", { name: "stack", exact: true }).click();
  await expect.poll(() => viewport.getAttribute("src"), { timeout: 20_000 }).not.toBe(before);

  // 3. An agent's edit on the open graph marks its tab with the agent dot.
  await engine.agent.call("graph.apply", {
    path: PATH,
    actor: "agent:test#1",
    edits: [{ AddNode: { id: node(2), op: "math.add", at: [260, 0] } }],
  });
  await expect(graphTab.locator("[data-presence]")).toBeVisible({ timeout: 15_000 });

  // 4. Closing the graph tab returns to the scene.
  await graphTab.click();
  await page.getByRole("button", { name: "Close gate.graph" }).click();
  await expect(graphTab).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "stack", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(viewport).toBeVisible();

  // 5. A card moved on the board tab updates the task as the human.
  const { task } = await engine.agent.call<{ task: { id: string } }>("task.create", {
    title: "Gate wall",
    role: "level-designer",
    actor: "agent:director#1",
  });
  await page.getByRole("button", { name: "Open an editor" }).click();
  await page.getByRole("menuitem", { name: /Task board/ }).click();
  const board = page.getByRole("region", { name: "Task board", exact: true });
  const card = board.getByRole("list", { name: "todo" }).getByRole("listitem", { name: new RegExp(task.id) });
  await expect(card).toBeVisible({ timeout: 15_000 });
  await card.dragTo(board.getByRole("list", { name: "in_progress" }));
  await expect
    .poll(async () => (await engine.agent.call<{ task: { status: string } }>("task.get", { id: task.id })).task.status)
    .toBe("in_progress");
  const after = await engine.agent.call<{ history: { actor: string }[] }>("task.get", { id: task.id });
  expect(after.history.at(-1)?.actor).toBe("human:local");
});
