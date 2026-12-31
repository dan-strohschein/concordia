// Multi-client play-tests (M22 22.3d): the engine's `net.playtest.*` and the server's `net.stats`.
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";

/** The most client windows one play-test opens. */
export const MAX_CLIENTS = 4;

/** A connection made worse on purpose; every number is one way. */
export interface Link {
  latency_ms: number;
  jitter_ms: number;
  /** 0 to 1. */
  loss: number;
}

export const GOOD_LINK: Link = { latency_ms: 0, jitter_ms: 0, loss: 0 };

export interface PlaytestClient {
  client: number;
  state: "starting" | "connecting" | "joined" | "refused" | "lost" | "closed" | "failed";
  player: number | null;
  link: Link;
  prediction: { entities: number; corrections: number; last_component: string | null } | null;
  interpolation: { behind_newest_ms: number | null; held_ticks: number } | null;
  error: string | null;
}

export interface PlaytestStatus {
  /** The server's address, while a play-test runs. */
  address: string | null;
  clients: PlaytestClient[];
}

/** The server's side: `net.stats`, as far as the panel shows it. */
export interface ServerStats {
  players: { player: number; total: { bytes: number; rpc_bytes: number } }[];
  rewinds: { used: number; refused: number } | null;
}

/** How a play-test goes; fails in a project without `[net]`, which has no play-tests. */
export const playtestStatus = (session: EditorSession) => session.call<PlaytestStatus>("net.playtest.status");

/** The server's statistics. */
export const serverStats = (session: EditorSession) => session.call<ServerStats>("net.stats", { top: 1 });

/** Plays the open scene with `clients` windows, each on `link`. */
export const startPlaytest = (session: EditorSession, clients: number, link: Link) =>
  session.call<PlaytestStatus>("net.playtest.start", { clients, ...link, actor: EDITOR_ACTOR });

/** Changes one client's connection while it plays. */
export const setLink = (session: EditorSession, client: number, change: Partial<Link>) =>
  session.call<PlaytestStatus>("net.playtest.link", { client, ...change, actor: EDITOR_ACTOR });

/** What the server sent each player, at some moment. */
export interface Sent {
  at: number;
  bytes: ReadonlyMap<number, number>;
}

/** The bytes `stats` counts per player, at `at` (milliseconds). */
export const sentBytes = (stats: ServerStats, at: number): Sent => ({
  at,
  bytes: new Map(stats.players.map((p) => [p.player, p.total.bytes + p.total.rpc_bytes])),
});

/** Bytes a second to `player` between two moments; `undefined` until both know the player. */
export function bytesPerSecond(from: Sent | undefined, to: Sent | undefined, player: number): number | undefined {
  const [before, after] = [from?.bytes.get(player), to?.bytes.get(player)];
  if (from === undefined || to === undefined || before === undefined || after === undefined) return undefined;
  // A new play-test counts from zero again.
  return to.at > from.at && after >= before ? ((after - before) * 1000) / (to.at - from.at) : undefined;
}
