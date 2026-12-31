// Lag, jitter and loss for one client, or for those still to start.
import { DraftField } from "../ui/Field";
import type { Link } from "./playtest";

/** The most lag or jitter the engine simulates, in milliseconds. */
const MOST_MS = 2000;

interface Props {
  /** Whose connection, for the fields' accessible names. */
  of: string;
  link: Link;
  onChange: (change: Partial<Link>) => void;
}

const within = (most: number) => (text: string) => {
  const n = Number(text.replace("%", ""));
  return text.trim() !== "" && Number.isFinite(n) && n >= 0 && n <= most ? n : undefined;
};
const wholeMs = (text: string) => {
  const n = within(MOST_MS)(text);
  return n === undefined ? undefined : Math.round(n);
};
const percent = (share: number) => String(Number((share * 100).toFixed(2)));

export function LinkFields({ of, link, onChange }: Props) {
  return (
    <>
      <td>
        <DraftField
          label={`${of}: lag one way, in milliseconds`}
          shown={String(link.latency_ms)}
          parse={wholeMs}
          onCommit={(n) => onChange({ latency_ms: n as number })}
        />
      </td>
      <td>
        <DraftField
          label={`${of}: jitter, in milliseconds`}
          shown={String(link.jitter_ms)}
          parse={wholeMs}
          onCommit={(n) => onChange({ jitter_ms: n as number })}
        />
      </td>
      <td>
        <DraftField
          label={`${of}: loss, in percent`}
          shown={percent(link.loss)}
          parse={within(100)}
          onCommit={(n) => onChange({ loss: (n as number) / 100 })}
        />
      </td>
    </>
  );
}
