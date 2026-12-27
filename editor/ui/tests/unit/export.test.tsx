// File → Export… (M19 19.9): one `package.build` as the editor, the wait for its `package` event,
// the report's sizes and problems, a build already running, and refusals.
import { act, fireEvent, render, screen, within } from "@testing-library/react";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { ExportDialog } from "../../src/export/ExportDialog";
import { formatBytes, parseStatus } from "../../src/export/package";
import { FakeEngine, oneEntity, RpcFailure } from "./support/engine";

const REPORT = {
  ok: true,
  error: null,
  game: "Lamp",
  version: "1.0.0",
  dev: false,
  backend: "vulkan",
  bundle: "lamp-1.0.0-linux-x86_64",
  executable: "lamp-1.0.0-linux-x86_64/lamp",
  archive: "lamp-1.0.0-linux-x86_64.tar.gz",
  archive_bytes: 12_340_000,
  player_bytes: 90_000_000,
  sizes: [
    { kind: "textures", entries: 12, bytes: 9_000_000, packed_bytes: 1_500_000 },
    { kind: "shaders", entries: 165, bytes: 2_000_000, packed_bytes: 400_000 },
  ],
  missing_variants: [] as { variant: string; reason: string }[],
  warnings: ["2 shipped assets state no licence"],
  unstated_licences: ["a.png", "b.png"],
  native_code: ["build/fog"],
};

const NOTHING = { running: null, out: "dist", report: null, error: null };

/** An engine whose `package.report` answers `status`, which a test changes as the build goes. */
async function setup(handlers: Record<string, (p: Record<string, unknown>) => unknown> = {}) {
  const status: { now: unknown } = { now: NOTHING };
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "package.report": () => status.now,
    "package.build": (p) => {
      status.now = { ...NOTHING, running: { out: p["out"], seconds: 0 } };
      return { out: p["out"], report: `${String(p["out"])}/package-report.ron` };
    },
    ...handlers,
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const closed = vi.fn();
  await act(async () => {
    render(<ExportDialog session={session} onClose={closed} />);
  });
  const finish = (answer: unknown) =>
    act(async () => {
      status.now = answer;
      engine.event({ topic: "package", event: "finished", out: "dist", ok: true, error: null });
    });
  return { engine, status, closed, finish };
}

const press = (name: string) =>
  act(async () => {
    fireEvent.click(screen.getByRole("button", { name }));
  });

test("sizes_and_answers_are_checked", () => {
  expect(formatBytes(999)).toBe("999 B");
  expect(formatBytes(12_340_000)).toBe("12.3 MB");
  expect(parseStatus({ ...NOTHING, report: REPORT }).report?.sizes).toHaveLength(2);
  expect(() => parseStatus({ ...NOTHING, report: { ok: true } })).toThrow(/package.report returned/);
  expect(() => parseStatus(null)).toThrow(/package.report returned/);
});

test("export_builds_once_as_the_editor_and_shows_the_report", async () => {
  const { engine, closed, finish } = await setup();
  await press("Export");
  expect(engine.called("package.build")).toEqual([{ out: "dist", dev: false, actor: "human:local" }]);
  expect(screen.getByRole("status").textContent).toMatch(/Building the game into dist/);
  await finish({ ...NOTHING, report: REPORT });
  expect(screen.getByRole("status").textContent).toBe(
    "Lamp 1.0.0 is in dist/lamp-1.0.0-linux-x86_64.tar.gz (12.3 MB).",
  );
  const rows = within(screen.getByRole("table", { name: "Sizes by kind" })).getAllByRole("row");
  expect(rows.map((r) => r.textContent)).toEqual([
    "KindItemsOn disk",
    "textures121.5 MB",
    "shaders165400.0 KB",
    "player190.0 MB",
  ]);
  expect(screen.getByRole("region", { name: "Warnings" }).textContent).toMatch(/state no licence/);
  expect(screen.getByRole("region", { name: /Native code/ }).textContent).toMatch(/needs Rust.*build\/fog/);
  expect(screen.queryByRole("region", { name: "Missing shader variants" })).toBeNull();
  await press("Done");
  expect(closed).toHaveBeenCalled();
});

test("a_failed_export_names_what_is_missing", async () => {
  const { finish } = await setup();
  await act(async () => {
    fireEvent.click(screen.getByRole("checkbox", { name: "Dev build" }));
  });
  await press("Export");
  await finish({
    ...NOTHING,
    report: {
      ...REPORT,
      ok: false,
      error: "1 of the game's shader variants don't compile",
      sizes: [],
      missing_variants: [{ variant: "render:forward.slang fs_main", reason: "undefined identifier" }],
    },
  });
  expect(screen.getByRole("status").getAttribute("data-state")).toBe("error");
  expect(screen.getByRole("status").textContent).toMatch(/don't compile/);
  expect(screen.getByRole("region", { name: "Missing shader variants" }).textContent).toMatch(
    /forward.slang fs_main: undefined identifier/,
  );
  expect(screen.queryByRole("table")).toBeNull();
});

test("a_build_already_running_is_picked_up", async () => {
  const running = { ...NOTHING, running: { out: "dist", seconds: 40 } };
  const { engine, finish } = await setup({});
  expect(screen.getByRole("button", { name: "Export" })).toBeTruthy();
  engine.handlers["package.report"] = () => running;
  const session = await EditorSession.open(new EngineClient(engine));
  await act(async () => {
    render(<ExportDialog session={session} onClose={() => {}} />);
  });
  expect(screen.getByText(/Building the game into dist/)).toBeTruthy();
  engine.handlers["package.report"] = () => ({ ...NOTHING, report: REPORT });
  await finish(undefined);
  expect(screen.getByText(/Lamp 1.0.0 is in dist/)).toBeTruthy();
  expect(engine.called("package.build")).toHaveLength(0);
});

test("a_refusal_is_shown_and_a_folder_outside_the_project_never_asked_for", async () => {
  const { engine } = await setup({
    "package.build": () => {
      throw new RpcFailure(-32021, "a package is being built into dist; wait for it to finish");
    },
  });
  fireEvent.change(screen.getByLabelText("Output folder"), { target: { value: "../out" } });
  expect(screen.getByRole("status").textContent).toMatch(/inside the project/);
  expect((screen.getByRole("button", { name: "Export" }) as HTMLButtonElement).disabled).toBe(true);
  expect(engine.called("package.build")).toHaveLength(0);
  fireEvent.change(screen.getByLabelText("Output folder"), { target: { value: "dist" } });
  await press("Export");
  expect(screen.getByRole("status").textContent).toMatch(/a package is being built/);
});

test("a_build_that_ended_while_the_dialog_was_closed_keeps_its_report", async () => {
  await setup({ "package.report": () => ({ ...NOTHING, report: REPORT }) });
  await press("Last report");
  expect(screen.getByRole("status").textContent).toMatch(/Lamp 1.0.0 is in dist/);
  await press("Export again");
  expect(screen.getByLabelText("Output folder")).toBeTruthy();
});
