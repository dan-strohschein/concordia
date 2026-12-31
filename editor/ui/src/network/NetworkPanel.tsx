// The Network panel (M22 22.3d): each play-test client's connection, which can be made worse while it
// plays, and how prediction, interpolation and bandwidth do. Before one runs, it sets the
// connection the next clients start with.
import { LinkFields } from "./LinkFields";
import { bytesPerSecond, type PlaytestClient } from "./playtest";
import "./network.css";
import type { Playtest, Traffic } from "./usePlaytest";

const STATES: Record<PlaytestClient["state"], string> = {
  starting: "Starting",
  connecting: "Connecting",
  joined: "In the game",
  refused: "Refused",
  lost: "Connection lost",
  closed: "Closed",
  failed: "Failed",
};

const kilobytes = (bytes: number | undefined) => (bytes === undefined ? "–" : `${(bytes / 1000).toFixed(1)} kB/s`);
const milliseconds = (ms: number | null | undefined) => (ms == null ? "–" : `${Math.round(ms)} ms`);

export function NetworkPanel({ playtest }: { playtest: Playtest }) {
  const { running, status, traffic, error, windows, link, change } = playtest;
  return (
    <section aria-label="Network panel" className="cn-net">
      {error !== undefined && (
        <p role="alert" className="cn-net-error">
          {error}
        </p>
      )}
      <table>
        <thead>
          <tr>
            <th>Client</th>
            <th title="Added to every message, so the round trip gets twice this">Lag, one way (ms)</th>
            <th title="How much each message's lag varies, more or less">Jitter (ms)</th>
            <th title="Unreliable messages lost each way">Loss (%)</th>
            <th>State</th>
            <th title="What the server sends this player">Received</th>
            <th title="Times the server's state differed from what the client predicted">Corrections</th>
            <th title="How long ago the server had what this client shows of others">Shown behind</th>
          </tr>
        </thead>
        <tbody>
          {running ? (
            status?.clients.map((c) => (
              <ClientRow key={c.client} client={c} traffic={traffic} onChange={(l) => change(c.client, l)} />
            ))
          ) : (
            <tr>
              <th scope="row">New clients</th>
              <LinkFields of="New clients" link={link} onChange={(l) => change(undefined, l)} />
              <td colSpan={4} className="cn-muted">
                {windows === 0
                  ? "To play with client windows, choose how many beside Play."
                  : "Press Play: this editor becomes the server."}
              </td>
            </tr>
          )}
        </tbody>
      </table>
      {running && <p className="cn-muted">{serverLine(status?.address, traffic)}</p>}
    </section>
  );
}

interface RowProps {
  client: PlaytestClient;
  traffic: Traffic | undefined;
  onChange: Parameters<typeof LinkFields>[0]["onChange"];
}

function ClientRow({ client, traffic, onChange }: RowProps) {
  const { player, prediction, interpolation, state } = client;
  const received = player === null ? undefined : bytesPerSecond(traffic?.before, traffic?.now, player);
  const blamed = prediction?.last_component;
  return (
    <>
      <tr data-state={state}>
        <th scope="row">Client {client.client}</th>
        <LinkFields of={`Client ${client.client}`} link={client.link} onChange={onChange} />
        <td className="cn-net-state">{STATES[state]}</td>
        <td>{kilobytes(received)}</td>
        <td title={blamed == null ? undefined : `Last differed: ${blamed}`}>{prediction?.corrections ?? "–"}</td>
        <td>{milliseconds(interpolation?.behind_newest_ms)}</td>
      </tr>
      {client.error !== null && (
        <tr>
          <td colSpan={8} className="cn-net-error">
            {client.error}
          </td>
        </tr>
      )}
    </>
  );
}

/** Where the server is, and how its lag compensation does. */
function serverLine(address: string | null | undefined, traffic: Traffic | undefined): string {
  const rewinds = traffic?.stats.rewinds;
  const checked =
    rewinds == null ? "" : ` Shots checked as players saw them: ${rewinds.used}; too long ago: ${rewinds.refused}.`;
  return `This editor is the server, at ${address ?? "–"}.${checked}`;
}
