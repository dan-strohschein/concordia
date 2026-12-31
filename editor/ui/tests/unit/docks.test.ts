// Dock visibility and the window grid (View menu; Studio docks only in team mode, M3 phase 3.8).
import { ALL_DOCKS, offeredDocks, visibleDocks, windowGrid } from "../../src/shell/docks";

const SOLO = { teamMode: false, networked: false };
const TEAM = { teamMode: true, networked: false };

test("team_docks_are_hidden_outside_team_mode", () => {
  const solo = visibleDocks(ALL_DOCKS, SOLO);
  expect(solo["Team Questions"]).toBe(false);
  expect(solo.Studio).toBe(false);
  expect(solo.Output).toBe(true);
  expect(visibleDocks(ALL_DOCKS, TEAM).Studio).toBe(true);
});

// The board and graphs open as workspace tabs now (ADR-0381, M18 18.3), so the bottom panel no
// longer grows for them: it is Output's height, a little taller for the Studio panel. Under it, the
// window's status bar (M18 18.7b).
test("the_bottom_panel_holds_output_and_the_studio_panel", () => {
  expect(windowGrid(visibleDocks(ALL_DOCKS, SOLO)).rows).toBe("30px 1fr 140px 24px");
  expect(windowGrid(visibleDocks(ALL_DOCKS, TEAM)).rows).toBe("30px 1fr 220px 24px");
  const none = { ...ALL_DOCKS, Output: false, Studio: false };
  expect(windowGrid(visibleDocks(none, TEAM)).rows).toBe("30px 1fr 0px 24px");
});

test("graphs_are_not_a_dock", () => {
  expect(Object.keys(ALL_DOCKS)).not.toContain("Graph");
});

// M18 18.7: the centre column may shrink below its content, so a wide viewport toolbar never pushes
// the right dock (or the run buttons) off the window.
test("the_centre_column_can_shrink_below_its_content", () => {
  expect(windowGrid(visibleDocks(ALL_DOCKS, SOLO)).columns.split(" ").slice(1, 3).join(" ")).toBe("minmax(0, 1fr)");
});

// M22 22.3d: the Network panel, for projects that can be play-tested with several clients.
test("the_network_panel_is_for_projects_with_a_net_section", () => {
  expect(visibleDocks(ALL_DOCKS, SOLO).Network).toBe(false);
  expect(offeredDocks(SOLO)).not.toContain("Network");
  const networked = { ...SOLO, networked: true };
  expect(offeredDocks(networked)).toEqual(["Scene", "FileSystem", "Inspector", "Agent Activity", "Output", "Network"]);
  expect(windowGrid(visibleDocks(ALL_DOCKS, networked)).rows).toBe("30px 1fr 220px 24px");
});
