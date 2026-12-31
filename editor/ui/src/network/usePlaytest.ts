// The play-test as the editor shows it: asked about once a second while one runs, and whenever the
// simulation starts or stops (an agent may start one too).
import { useCallback, useEffect, useRef, useState } from "react";

import { Coalescer } from "../engine/coalesce";
import type { EditorSession } from "../engine/session";
import {
  GOOD_LINK,
  type Link,
  type PlaytestStatus,
  playtestStatus,
  type Sent,
  sentBytes,
  serverStats,
  type ServerStats,
  setLink,
  startPlaytest,
} from "./playtest";

const REFRESH_MS = 1000;

/** The server's statistics, with the two latest byte counts to tell a rate from. */
export interface Traffic {
  stats: ServerStats;
  before: Sent | undefined;
  now: Sent;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function usePlaytest(session: EditorSession) {
  const [status, setStatus] = useState<PlaytestStatus>();
  const [traffic, setTraffic] = useState<Traffic>();
  const [error, setError] = useState<string>();
  /** How many windows Play opens; 0 plays in the editor alone. */
  const [windows, setWindows] = useState(0);
  /** The connection new clients start with. */
  const [link, setStartLink] = useState<Link>(GOOD_LINK);
  const refresh = useRef<() => void>(undefined);
  const running = status !== undefined && status.address !== null;

  useEffect(() => {
    let stopped = false;
    const ask = new Coalescer(async () => {
      const status = await playtestStatus(session);
      if (stopped) return;
      setStatus(status);
      if (status.address === null) return setTraffic(undefined);
      const stats = await serverStats(session);
      if (stopped) return;
      const now = sentBytes(stats, performance.now());
      setTraffic((last) => ({ stats, before: last?.now, now }));
    });
    refresh.current = () => ask.request();
    ask.request();
    const unsubscribe = session.onEvent((e) => (e.topic === "sim" ? ask.request() : undefined));
    return () => {
      stopped = true;
      unsubscribe();
    };
  }, [session]);

  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => refresh.current?.(), REFRESH_MS);
    return () => clearInterval(timer);
  }, [running]);

  /** Starts the chosen number of windows; true if it did. */
  const start = useCallback(async () => {
    setError(undefined);
    try {
      setStatus(await startPlaytest(session, windows, link));
      return true;
    } catch (e) {
      setError(message(e));
      return false;
    }
  }, [session, windows, link]);

  /** Changes a client's connection, or the one new clients start with. */
  const change = useCallback(
    (client: number | undefined, change: Partial<Link>) => {
      if (client === undefined) return setStartLink((l) => ({ ...l, ...change }));
      setError(undefined);
      setLink(session, client, change).then(setStatus, (e: unknown) => setError(message(e)));
    },
    [session],
  );

  return {
    networked: status !== undefined,
    running,
    status,
    traffic,
    error,
    windows,
    setWindows,
    link,
    start,
    change,
  };
}

export type Playtest = ReturnType<typeof usePlaytest>;
