// Multi-client play-tests in the editor (M22 22.3d): the Network panel over a fake engine.
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { NetworkPanel } from "../../src/network/NetworkPanel";
import { bytesPerSecond, type PlaytestClient, type PlaytestStatus } from "../../src/network/playtest";
import { usePlaytest } from "../../src/network/usePlaytest";
import { FakeEngine, oneEntity, RpcFailure } from "./support/engine";

const client = (n: number, more: Partial<PlaytestClient> = {}): PlaytestClient => ({
  client: n,
  state: "joined",
  player: n - 1,
  link: { latency_ms: 0, jitter_ms: 0, loss: 0 },
  prediction: { entities: 1, corrections: 3, last_component: "Transform" },
  interpolation: { behind_newest_ms: 99.6, held_ticks: 0 },
  error: null,
  ...more,
});

const IDLE: PlaytestStatus = { address: null, clients: [] };

/** An engine whose play-test is `now.status`; the server sends player 0 5,000 bytes per question. */
function playtestEngine(now: { status: PlaytestStatus }) {
  let bytes = 0;
  return new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "net.playtest.status": () => now.status,
    "net.playtest.start": (p) => {
      const count = Number(p["clients"]);
      now.status = { ...IDLE, address: "127.0.0.1:9", clients: Array.from({ length: count }, (_, i) => client(i + 1)) };
      return now.status;
    },
    "net.playtest.link": () => now.status,
    "net.stats": () => {
      bytes += 5000;
      return { players: [{ player: 0, total: { bytes, rpc_bytes: 0 } }], rewinds: { used: 7, refused: 1 } };
    },
  });
}

function Panel({ session }: { session: EditorSession }) {
  const playtest = usePlaytest(session);
  return (
    <>
      <button onClick={() => playtest.setWindows(2)}>two</button>
      <button onClick={() => void playtest.start()}>start</button>
      <NetworkPanel playtest={playtest} />
    </>
  );
}

const advance = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));

async function panel(engine: FakeEngine) {
  const session = await EditorSession.open(new EngineClient(engine));
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "setTimeout", "clearTimeout", "performance"] });
  render(<Panel session={session} />);
  await advance(10);
}

afterEach(() => {
  vi.useRealTimers();
});

const type = (label: string, value: string) => {
  const field = screen.getByLabelText(label);
  fireEvent.change(field, { target: { value } });
  fireEvent.keyDown(field, { key: "Enter" });
};

test("new_clients_start_with_the_connection_set_before_play", async () => {
  const engine = playtestEngine({ status: IDLE });
  await panel(engine);
  expect(screen.getByText(/choose how many beside Play/)).toBeTruthy();
  fireEvent.click(screen.getByText("two"));
  type("New clients: lag one way, in milliseconds", "75");
  type("New clients: jitter, in milliseconds", "10");
  type("New clients: loss, in percent", "1");
  // Not numbers the engine takes: nothing changes.
  type("New clients: loss, in percent", "150");
  type("New clients: jitter, in milliseconds", "-3");
  fireEvent.click(screen.getByText("start"));
  await advance(10);
  expect(engine.called("net.playtest.start")).toEqual([
    { clients: 2, latency_ms: 75, jitter_ms: 10, loss: 0.01, actor: "human:local" },
  ]);
  expect(screen.getAllByText("In the game")).toHaveLength(2);
});

test("a_clients_connection_changes_while_it_plays", async () => {
  const engine = playtestEngine({ status: { ...IDLE, address: "127.0.0.1:9", clients: [client(1), client(2)] } });
  await panel(engine);
  type("Client 2: lag one way, in milliseconds", "120");
  await advance(10);
  expect(engine.called("net.playtest.link")).toEqual([{ client: 2, latency_ms: 120, actor: "human:local" }]);
});

test("the_panel_shows_how_each_client_does", async () => {
  const failed = client(2, { state: "failed", player: null, prediction: null, interpolation: null, error: "no scene" });
  const engine = playtestEngine({ status: { ...IDLE, address: "127.0.0.1:9", clients: [client(1), failed] } });
  await panel(engine);
  await advance(1000);
  const one = within(screen.getByRole("row", { name: /Client 1/ }));
  expect(one.getByText("5.0 kB/s")).toBeTruthy();
  expect(one.getByText("3").getAttribute("title")).toBe("Last differed: Transform");
  expect(one.getByText("100 ms")).toBeTruthy();
  expect(screen.getByRole("row", { name: /Client 2/ }).getAttribute("data-state")).toBe("failed");
  expect(screen.getByText("no scene")).toBeTruthy();
  expect(screen.getByText(/at 127.0.0.1:9.*saw them: 7; too long ago: 1/)).toBeTruthy();
});

test("nothing_is_asked_while_no_play_test_runs_until_the_simulation_changes", async () => {
  const now = { status: IDLE };
  const engine = playtestEngine(now);
  await panel(engine);
  await advance(10_000);
  expect(engine.called("net.playtest.status")).toHaveLength(1);
  // An agent starts one.
  now.status = { ...IDLE, address: "127.0.0.1:9", clients: [client(1)] };
  engine.event({ topic: "sim", state: "playing" });
  await advance(10);
  expect(screen.getByText("In the game")).toBeTruthy();
});

test("a_play_test_that_cannot_start_says_why", async () => {
  const engine = playtestEngine({ status: IDLE });
  engine.handlers["net.playtest.start"] = () => {
    throw new RpcFailure(-32602, "no concordia program to start clients with");
  };
  await panel(engine);
  fireEvent.click(screen.getByText("start"));
  await advance(10);
  expect(screen.getByRole("alert").textContent).toContain("no concordia program");
});

test("a_rate_needs_two_counts_of_the_same_play_test", () => {
  const sent = (at: number, bytes: number) => ({ at, bytes: new Map([[0, bytes]]) });
  expect(bytesPerSecond(undefined, sent(1000, 10), 0)).toBeUndefined();
  expect(bytesPerSecond(sent(0, 10), sent(2000, 4010), 0)).toBe(2000);
  expect(bytesPerSecond(sent(0, 10), sent(2000, 4010), 1)).toBeUndefined();
  expect(bytesPerSecond(sent(0, 5000), sent(1000, 10), 0)).toBeUndefined();
});
