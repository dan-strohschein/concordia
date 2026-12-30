// The behavior editor's forms (M23b 23b.3): values as text and back, which layer a setting comes
// from, score factors' edits, and what each panel sends to the engine.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, test, vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import type { BrainGraph } from "../../src/behavior/brain";
import { addFactor, factorsOf, setCurve, setSource } from "../../src/behavior/factorEdits";
import { isProfile, isQuery, mayBeBrain } from "../../src/behavior/files";
import { KeysPanel } from "../../src/behavior/KeysPanel";
import { graphTab } from "../../src/behavior/open";
import { namesIn, pointer, type ProfileReading, valueOf } from "../../src/behavior/profile";
import { ProfilePanel } from "../../src/behavior/ProfilePanel";
import { become, FILTERS, GENERATORS, mapOf, MEASURES } from "../../src/behavior/query";
import { QueryPanel } from "../../src/behavior/QueryPanel";
import { addPoint, movePoint } from "../../src/behavior/ScoreCurve";
import { step } from "../../src/behavior/useFileEdit";
import * as values from "../../src/behavior/values";
import { EditorSession } from "../../src/engine/session";
import { FakeEngine, type Handler, oneEntity, RpcFailure } from "./support/engine";

async function connect(handlers: Record<string, Handler>) {
  const engine = new FakeEngine({ ...oneEntity({ translation: [0, 0, 0] }), ...handlers });
  const session = await EditorSession.open(new EngineClient(engine));
  return { engine, session };
}
const type = (box: HTMLElement, text: string) => {
  fireEvent.change(box, { target: { value: text } });
  fireEvent.keyDown(box, { key: "Enter" });
};

const READING: ProfileReading = {
  profile: {
    brain: "ai/goat.bt.ron",
    settings: { moves: { walk: 1.5 }, actions: { butt: { max_range: 1.5 } }, keys: { worry: { Float: 1 } } },
    variants: { brave: { moves: { walk: 3 }, calls: { answers: { help: true } } } },
  },
  defaults: {
    moves: { walk: 2, run: 4, turn: 180, face_travel: true, can_dodge: true, reaction: [0.2, 0.4] },
    senses: { sight_range: 12, sight_fov: 90, hearing_range: 8, memory_seconds: 5, eye_height: 1.6, notices: [] },
    interest: { notices: "OtherSides", pick: "Strongest", enabled: true },
    lost_sight: "GoToLastSeen" as unknown as Record<string, unknown>,
    give_up: { after_seconds: "Never", beyond_home: "Never", rest_seconds: 5 },
    calls: { range: 20, answers: {}, delay: [0.2, 1], pass_on: false, join: false },
    pool: { limit: 1, order: "Fair", hold_seconds: 0 },
    action: { min_range: 0, max_range: 2, weight: 1, cooldown: 0, turn: null, enabled: true },
  },
  brains: { "ai/goat.bt.ron": { keys: { worry: "Float", scare: "Entity", calm: "Bool" }, actions: ["butt", "kick"] } },
  problems: [{ at: "settings.actions.butt", problem: "it reaches too far" }],
};

test("each_kind_of_value_reads_back_what_it_shows", () => {
  const samples: [values.Kind, unknown][] = [
    [values.number, 1.25],
    [values.whole, -3],
    [values.truth, false],
    [values.span, [0.2, 1]],
    [values.place, [1, 2.5, -3]],
    [values.list, [4, 8]],
    [values.sides, []],
    [values.sides, ["player", "town"]],
    [values.notice, "OtherSides"],
    [values.notice, { Sides: ["player"] }],
    [values.limit, "Never"],
    [values.limit, { At: 12 }],
    [values.pick, "Nearest"],
    [values.order, "Fair"],
  ];
  for (const [kind, value] of samples) expect(kind.read(kind.show(value))).toEqual({ value });
  expect(values.number.show(0.1 + 0.2)).toBe("0.3");
  for (const [kind, text] of [
    [values.number, "fast"],
    [values.number, ""],
    [values.number, "1, 2"],
    [values.whole, "1.5"],
    [values.span, "1"],
    [values.place, "1, 2"],
    [values.limit, "often"],
    [values.text, "  "],
  ] as const)
    expect(kind.read(text)).toHaveProperty("wrong");
});

test("a_setting_comes_from_its_layer_the_profile_or_the_engine", () => {
  const at = (variant: string | undefined, ...path: string[]) => valueOf(READING, variant, path, "fallback");
  expect(at("brave", "moves", "walk")).toEqual({ value: 3, from: "here" });
  expect(at(undefined, "moves", "walk")).toEqual({ value: 1.5, from: "here" });
  expect(at("brave", "actions", "butt", "max_range")).toEqual({ value: 1.5, from: "profile" });
  expect(at("brave", "moves", "run")).toEqual({ value: "fallback", from: "default" });
  expect(namesIn(READING, "brave", ["calls", "answers"])).toEqual(["help"]);
  expect(namesIn(READING, "brave", ["actions"])).toEqual(["butt"]);
  expect(pointer(undefined, ["brain"])).toBe("/brain");
  expect(pointer("a/b", ["brain"])).toBe("/variants/a~1b/brain");
  expect(pointer(undefined, ["moves", "walk"])).toBe("/settings/moves/walk");
  expect(step("~/")).toBe("/~0~1");
});

test("profiles_and_queries_open_in_their_own_tabs", async () => {
  const { session } = await connect({});
  expect(await graphTab(session, "ai/goat.profile.ron")).toEqual({ kind: "profile", path: "ai/goat.profile.ron" });
  expect(await graphTab(session, "ai/away.query.ron")).toEqual({ kind: "query", path: "ai/away.query.ron" });
  expect([isProfile("ai/goat.bt.ron"), isQuery("ai/.query.ron"), mayBeBrain("ai/goat.profile.ron")]).toEqual([
    false,
    false,
    false,
  ]);
});

test("the_profile_form_sends_one_change_for_the_layer_shown", async () => {
  const { engine, session } = await connect({
    "ai.profile_read": () => READING,
    "ai.file_edit": () => ({ changed: true, problems: [] }),
    "project.files": () => ({ files: [] }),
  });
  const open = vi.fn();
  render(<ProfilePanel session={session} path="ai/goat.profile.ron" onOpenBrain={open} />);
  const sent = async (at: string, value: unknown) =>
    waitFor(() => expect(engine.called("ai.file_edit").at(-1)?.["changes"]).toEqual([{ at, value }]));
  expect(await screen.findByText(/actions.butt: it reaches too far/)).toBeTruthy();
  // Everything the engine does by default shows its value.
  expect((screen.getByLabelText("Running speed") as HTMLInputElement).value).toBe("4");
  expect((screen.getByLabelText("Gives up after") as HTMLInputElement).value).toBe("never");
  type(screen.getByLabelText("Running speed"), "5");
  await sent("/settings/moves/run", 5);
  fireEvent.click(screen.getByLabelText("Reset Walking speed"));
  await sent("/settings/moves/walk", null);
  type(screen.getByLabelText("worry"), "0.5");
  await sent("/settings/keys/worry", { Float: 0.5 });
  fireEvent.change(screen.getByLabelText("calm"), { target: { value: "yes" } });
  await sent("/settings/keys/calm", { Bool: true });
  // A key that holds someone can't be written in a file.
  expect(screen.queryByLabelText("scare")).toBeNull();
  fireEvent.change(screen.getByLabelText("Loses sight"), { target: { value: "Search" } });
  await sent("/settings/lost_sight", { Search: { seconds: 6, radius: 6 } });
  type(screen.getByLabelText("Needs a turn from of butt"), "strike");
  await sent("/settings/actions/butt/turn", { pool: "strike", cost: 1 });

  fireEvent.click(screen.getByRole("tab", { name: "brave" }));
  expect((screen.getByLabelText("Walking speed") as HTMLInputElement).value).toBe("3");
  type(screen.getByLabelText("Up to of butt"), "1");
  await sent("/variants/brave/actions/butt/max_range", 1);
  fireEvent.click(screen.getByText("Remove this variant"));
  await sent("/variants/brave", null);
  fireEvent.click(screen.getByText("Open its brain"));
  expect(open).toHaveBeenCalledWith("ai/goat.bt.ron");
});

test("what_the_engine_refuses_is_said_and_unreadable_text_is_not_sent", async () => {
  const { engine, session } = await connect({
    "ai.profile_read": () => READING,
    "ai.file_edit": () => {
      throw new RpcFailure(-32602, "settings.moves.walk: must not be negative");
    },
    "project.files": () => ({ files: [] }),
  });
  render(<ProfilePanel session={session} path="ai/goat.profile.ron" onOpenBrain={() => undefined} />);
  const walk = await screen.findByLabelText("Walking speed");
  type(walk, "slow");
  expect(screen.getByText("Type a number.")).toBeTruthy();
  expect(engine.called("ai.file_edit")).toEqual([]);
  type(walk, "-1");
  expect(await screen.findByText(/must not be negative/)).toBeTruthy();
});

const GRAPH: BrainGraph = {
  id: "g",
  kind: "Behavior",
  nodes: {
    option: {
      op: "behavior.option",
      inputs: { name: { Value: { Text: "hide" } }, factor2: { Link: ["bend", "out"] } },
    },
    bend: {
      op: "utility.polynomial",
      inputs: { key: { Value: { Text: "worry" } }, exponent: { Value: { Float: 3 } } },
    },
  },
  exec: [],
  layout: {},
  variables: [
    { name: "worry", ty: "f32" },
    { name: "scare", ty: "EntityId" },
  ],
};

test("a_factors_curve_and_source_change_by_graph_edits", () => {
  const [bend] = factorsOf(GRAPH, "option");
  if (bend === undefined) throw new Error("no factor");
  const same = setCurve(GRAPH, "option", bend, { Polynomial: { exponent: 2 } });
  expect(same).toEqual([{ SetValue: { node: "bend", pin: "exponent", value: { Float: 2 } } }]);
  // Another shape is another node, still fed by the same key and on the same pin.
  const [gone, added, points, fed, linked] = setCurve(GRAPH, "option", bend, {
    Piecewise: {
      points: [
        [0, 1],
        [0.5, 0],
      ],
    },
  });
  const id = (added as { AddNode: { id: string; op: string } }).AddNode.id;
  expect(gone).toEqual({ RemoveNode: { id: "bend" } });
  expect(added).toEqual({ AddNode: { id, op: "utility.piecewise", at: null } });
  expect(points).toEqual({ SetValue: { node: id, pin: "points", value: { Text: "0 1, 0.5 0" } } });
  expect(fed).toEqual({ SetValue: { node: id, pin: "key", value: { Text: "worry" } } });
  expect(linked).toEqual({ Connect: { from: id, from_pin: "out", to: "option", to_pin: "factor2" } });
  // A new factor takes the next number, whatever numbers are free.
  expect(addFactor(GRAPH, "option", "worry").at(-1)).toMatchObject({ Connect: { to_pin: "factor3" } });
  expect(setSource(bend, "value", "")).toEqual([
    { Disconnect: { to: "bend", to_pin: "key" } },
    { SetValue: { node: "bend", pin: "value", value: { Float: 1 } } },
  ]);
});

test("curve_points_stay_in_order_and_inside", () => {
  const points: [number, number][] = [
    [0, 0],
    [0.5, 1],
    [1, 0],
  ];
  expect(movePoint(points, 1, [2, -1])[1]).toEqual([1, 0]);
  expect(movePoint(points, 0, [0.9, 0.333])[0]).toEqual([0.5, 0.33]);
  expect(addPoint(points, [0.25, 0.5]).map(([x]) => x)).toEqual([0, 0.25, 0.5, 1]);
});

test("a_part_that_becomes_another_keeps_whom_it_is_about", () => {
  const threat = { Key: "threat" };
  const grid = become(GENERATORS, "Grid", { Ring: { around: threat, radii: [4], count: 8 } });
  expect(grid).toEqual({ Grid: { around: threat, half_extent: 8, spacing: 2 } });
  expect(become(MEASURES, "Angle", { Distance: threat })).toEqual({ Angle: threat });
  expect(become(FILTERS, "HiddenFrom", { SeenBy: { from: threat, eye_height: 1 } })).toEqual({
    HiddenFrom: { from: threat, eye_height: 1 },
  });
  expect(become(FILTERS, "Reachable", { SeenBy: { from: threat } })).toBe("Reachable");
  expect(become(MEASURES, "Distance", "PathLength")).toEqual({ Distance: "Me" });
});

test("the_query_form_sends_changes_and_tries_the_query", async () => {
  const query = {
    generator: { Ring: { around: { Key: "threat" }, radii: [8], count: 16 } },
    filters: ["Reachable", { Within: { measure: { Distance: "Me" }, min: null, max: 9 } }],
    scores: [{ measure: "PathLength", range: [30, 0], curve: { Linear: { slope: 1, intercept: 0 } } }],
    on_navmesh: true,
  };
  const point = (index: number, dropped: string | null) => ({
    index,
    position: [index, 0, 2],
    score: dropped === null ? 0.5 : 0,
    measures: [],
    dropped,
  });
  const { engine, session } = await connect({
    "ai.query_read": () => ({ query, problem: null }),
    "ai.file_edit": () => ({ changed: true, problems: [] }),
    "ai.curve_sample": (p) => ({ curve: p["curve"], values: (p["at"] as number[]).map(() => 0.5) }),
    "query.run": () => ({ rows: [{ id: "a1", components: { Name: "Archer" } }] }),
    "ai.query_run": () => ({
      best: point(1, null),
      made: 2,
      dropped: 1,
      points: [point(0, "out of sight"), point(1, null)],
    }),
  });
  render(<QueryPanel session={session} path="ai/away.query.ron" />);
  const sent = async (at: string, value: unknown) =>
    waitFor(() => expect(engine.called("ai.file_edit").at(-1)?.["changes"]).toEqual([{ at, value }]));
  type(await screen.findByLabelText("Radii of the points"), "4, 8");
  await sent("/generator/Ring/radii", [4, 8]);
  type(screen.getByLabelText("Around of the points: key"), "foe");
  await sent("/generator/Ring/around", { Key: "foe" });
  type(screen.getByLabelText("At least of rule 2"), "3");
  await sent("/filters/1/Within/min", 3);
  fireEvent.click(screen.getByLabelText("No at most of rule 2"));
  await sent("/filters/1/Within/max", null);
  fireEvent.change(screen.getByLabelText("Whom of rule 2"), { target: { value: "Key" } });
  await sent("/filters/1/Within/measure/Distance", { Key: "threat" });
  fireEvent.click(screen.getByLabelText("Remove rule 1"));
  await sent("/filters/0", null);
  type(await screen.findByLabelText("Slope of score 1"), "2");
  await sent("/scores/0/curve", { Linear: { slope: 2, intercept: 0 } });

  await screen.findByRole("option", { name: "Archer" });
  const button = screen.getByRole("button", { name: "Try it" });
  await act(async () => fireEvent.click(button));
  expect(engine.called("ai.query_run")).toEqual([{ entity: "a1", query: "ai/away.query.ron", limit: 2000 }]);
  expect(await screen.findByText(/2 points, 1 dropped. The best scores 0.50./)).toBeTruthy();
});

test("points_on_the_map_keep_their_shape", () => {
  const at = (x: number, z: number) => ({
    index: 0,
    position: [x, 0, z] as [number, number, number],
    score: 1,
    dropped: null,
  });
  const map = mapOf([at(0, 0), at(10, 5)], 116);
  expect(map.map((p) => [p.x, p.y])).toEqual([
    [8, 8],
    [108, 58],
  ]);
  expect(mapOf([at(3, 3)], 100)[0]).toMatchObject({ x: 8, y: 8 });
});

test("renaming_a_key_shows_what_changes_before_it_does", async () => {
  const { engine, session } = await connect({
    "ai.key_rename": (p) => {
      if (p["to"] === "call") throw new RpcFailure(-32602, "the engine fills `call` itself, by that name");
      const mentions = [{ path: "scripts/a.rs", line: 3, text: 'has("scare")' }];
      return { renamed: [["scare", p["to"]]], files: ["ai/goat.bt.ron", "ai/goat.profile.ron"], mentions };
    },
  });
  const edits = vi.fn();
  render(<KeysPanel session={session} path="ai/goat.graph.ron" graph={GRAPH} onEdit={edits} />);
  fireEvent.click(screen.getByRole("button", { name: "scare" }));
  const dialog = within(screen.getByRole("dialog", { name: "Rename scare" }));
  const rename = () => dialog.getByRole("button", { name: "Rename" }) as HTMLButtonElement;
  expect(rename().disabled).toBe(true);
  fireEvent.change(dialog.getByLabelText("New name"), { target: { value: "call" } });
  expect(await dialog.findByText(/the engine fills/)).toBeTruthy();
  expect(rename().disabled).toBe(true);
  fireEvent.change(dialog.getByLabelText("New name"), { target: { value: "threat" } });
  expect(await dialog.findByText("ai/goat.profile.ron")).toBeTruthy();
  expect(dialog.getByText(/scripts\/a.rs:3/)).toBeTruthy();
  expect(engine.called("ai.key_rename").every((p) => p["preview"] === true)).toBe(true);
  fireEvent.click(rename());
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(engine.called("ai.key_rename").at(-1)).toMatchObject({ from: "scare", to: "threat" });
  expect(engine.called("ai.key_rename").at(-1)).not.toHaveProperty("preview");

  fireEvent.change(screen.getByLabelText("New key"), { target: { value: "worry" } });
  expect((screen.getByRole("button", { name: "Add" }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.change(screen.getByLabelText("New key"), { target: { value: "calm" } });
  fireEvent.click(screen.getByRole("button", { name: "Add" }));
  expect(edits).toHaveBeenLastCalledWith([{ SetVariable: { name: "calm", ty: "f32", default: null } }]);
  fireEvent.click(screen.getByLabelText("Forget worry"));
  expect(edits).toHaveBeenLastCalledWith([{ RemoveVariable: { name: "worry" } }]);
});
