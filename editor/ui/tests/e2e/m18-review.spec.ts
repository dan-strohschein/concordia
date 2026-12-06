// M18 review images (run with M18_REVIEW=1): each restyle step's screens, for the author's approval.
import { expect, test } from "./engine";
import { review, reviewing } from "./review";

test.skip(!reviewing, "review images only with M18_REVIEW=1");
test.use({ studio: true, viewport: { width: 1440, height: 900 } });

test("review_18_5_window_frame", async ({ page, engine }) => {
  const { task } = await engine.agent.call<{ task: { id: string } }>("task.create", {
    title: "Ridge boulders",
    role: "level-designer",
    actor: "agent:director#1",
  });
  await engine.agent.call("task.claim", { id: task.id, actor: "agent:level-designer#1" });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(page.getByText("1 agent working")).toBeVisible({ timeout: 15_000 });
  await review(page, "18.5", "editing");
  await page.getByTitle("Play", { exact: true }).click();
  await expect(page.getByRole("status", { name: "Simulation running" })).toBeVisible();
  await review(page, "18.5", "playing");
  await page.getByTitle("Stop", { exact: true }).click();
  await page.getByRole("menuitem", { name: "Editor" }).click();
  await review(page, "18.5", "editor-menu");
});

test("review_18_5b_tab_extras", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await page.getByRole("button", { name: "Open an editor" }).click();
  await review(page, "18.5b", "plus-menu");
  await page.getByRole("menuitem", { name: /Task board/ }).click();
  await expect(page.getByRole("tab", { name: "Task board", selected: true })).toBeVisible();
  await page.getByRole("menuitem", { name: "Studio" }).click();
  await review(page, "18.5b", "studio-menu");
});
