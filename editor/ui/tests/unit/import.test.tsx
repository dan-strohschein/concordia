// File → Import… and Export… (M18 18.30): the source cards (Unity greyed out), the dry run
// as the source and folder change, the import as one call, and the menu's two entries.
import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { ImportDialog } from "../../src/import/ImportDialog";
import { defaultDest, describeSummary, destProblem, parseScan, refusal } from "../../src/import/sources";
import { useFileMenu } from "../../src/shell/useFileMenu";
import { FakeEngine, oneEntity, RpcFailure } from "./support/engine";

const SUMMARY = { scenes: 2, prefabs: 0, materials: 1, assets: 5, entities: 40, files: 8 };
const scan = {
  summary: SUMMARY,
  files: [],
  counts: [],
  report: { summary: { info: 0, approximated: 3, dropped: 0, needs_agent: 1, blocked: 0 } },
};

test("the_default_folder_and_its_checks", () => {
  expect(defaultDest("C:/Games/Night Market")).toBe("imported/night_market");
  expect(defaultDest("/exports/Level1.ixbundle/")).toBe("imported/level1");
  expect(defaultDest("/")).toBe("imported/project");
  expect(destProblem("imported/a")).toBeUndefined();
  expect(destProblem("")).toMatch(/Choose a folder/);
  expect(destProblem("/abs")).toMatch(/inside the project/);
  expect(destProblem("a/../../b")).toMatch(/inside the project/);
  expect(describeSummary(SUMMARY)).toBe("2 scenes, 1 material, 5 assets");
  expect(describeSummary({ ...SUMMARY, scenes: 0, materials: 0, assets: 0 })).toBe("nothing to import");
  expect(() => parseScan({ summary: {} })).toThrow(/import.scan returned/);
  expect(refusal("cannot read bundle.json: No such file or directory (os error 2)", "bundle.json")).toBe(
    "This folder has no bundle.json: choose the folder that holds it.",
  );
  expect(refusal("scene main.tscn: bad header", "project.godot")).toBe("scene main.tscn: bad header");
});

async function setup(handlers: Record<string, (p: Record<string, unknown>) => unknown> = {}) {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "import.scan": () => scan,
    "import.run": () => ({ summary: SUMMARY, files_written: 9, report: "imported/game/import-report.ron" }),
    ...handlers,
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const pick = vi.fn(async () => "/games/My Game");
  const closed = vi.fn();
  render(<ImportDialog session={session} picker={pick} onClose={closed} />);
  return { engine, pick, closed };
}

/** Lets the dry run's pause pass and its answer arrive. */
async function settle() {
  await act(async () => {
    await new Promise((r) => setTimeout(r, 350));
  });
}

test("unity_is_shown_but_greyed_out", async () => {
  await setup();
  const unity = screen.getByRole("radio", { name: /Unity/ });
  expect((unity as HTMLButtonElement).disabled).toBe(true);
  expect(unity.textContent).toMatch(/Soon/);
  expect(screen.getByRole("radio", { name: /Godot/ }).getAttribute("aria-checked")).toBe("true");
});

test("browsing_picks_the_source_and_the_dry_run_says_what_comes_in", async () => {
  const { engine, pick } = await setup();
  expect((screen.getByRole("button", { name: "Import" }) as HTMLButtonElement).disabled).toBe(true);
  await act(async () => {
    fireEvent.click(screen.getByRole("radio", { name: /Unreal/ }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Browse…" }));
  });
  expect(pick).toHaveBeenCalledWith("unreal");
  expect((screen.getByLabelText("Destination folder") as HTMLInputElement).value).toBe("imported/my_game");
  await settle();
  expect(engine.called("import.scan").at(-1)).toEqual({
    format: "unreal",
    source: "/games/My Game",
    dest: "imported/my_game",
  });
  expect(screen.getByRole("status").textContent).toMatch(/Will import 2 scenes, 1 material, 5 assets/);
  expect(screen.getByRole("status").textContent).toMatch(/3 approximated · 1 left for an agent/);
  expect((screen.getByRole("button", { name: "Import" }) as HTMLButtonElement).disabled).toBe(false);
});

test("an_unsupported_source_shows_the_engines_reason_and_cant_import", async () => {
  await setup({
    "import.scan": () => {
      throw new RpcFailure(-32602, "/tmp/x/project.godot: No such file (a Godot project folder has a project.godot)");
    },
  });
  fireEvent.change(screen.getByLabelText("Source folder"), { target: { value: "/tmp/x" } });
  await settle();
  expect(screen.getByRole("status").getAttribute("data-state")).toBe("error");
  expect(screen.getByRole("status").textContent).toBe(
    "This folder has no project.godot: choose the folder that holds it.",
  );
  expect((screen.getByRole("button", { name: "Import" }) as HTMLButtonElement).disabled).toBe(true);
});

test("a_folder_outside_the_project_is_refused_without_asking_the_engine", async () => {
  const { engine } = await setup();
  fireEvent.change(screen.getByLabelText("Source folder"), { target: { value: "/games/g" } });
  fireEvent.change(screen.getByLabelText("Destination folder"), { target: { value: "../outside" } });
  await settle();
  expect(screen.getByRole("status").textContent).toMatch(/inside the project/);
  expect(engine.called("import.scan")).toHaveLength(0);
});

test("import_runs_once_as_the_editor_and_reports_what_it_wrote", async () => {
  const { engine, closed } = await setup();
  fireEvent.change(screen.getByLabelText("Source folder"), { target: { value: "/games/game" } });
  await settle();
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
  });
  expect(engine.called("import.run")).toEqual([
    { format: "godot", source: "/games/game", dest: "imported/game", actor: "human:local" },
  ]);
  expect(screen.getByRole("status").textContent).toMatch(/9 files written/);
  expect(screen.getByText(/imported\/game\/import-report.ron/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Done" }));
  expect(closed).toHaveBeenCalled();
});

test("the_file_menu_offers_import_and_export", async () => {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "package.report": () => ({ running: null, out: "dist", report: null, error: null }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const { result } = renderHook(() => useFileMenu(session));
  expect(result.current.menu.label).toBe("File");
  const items = result.current.menu.items.filter((i) => i !== "separator");
  expect(items.map((i) => i.label)).toEqual(["Import…", "Export…"]);
  act(() => items[1]?.run());
  await act(async () => {
    render(<>{result.current.dialog}</>);
  });
  expect(screen.getByRole("dialog", { name: "Export" }).textContent).toMatch(/Export the game/);
});
