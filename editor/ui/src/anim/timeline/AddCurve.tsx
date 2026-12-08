// Add Curve… (M20 20.7): pick one of the rig's animatable channels that the clip doesn't key yet
// (from `rig.read`'s `channels`); the curve starts with one key at the playhead, at the channel's
// initial value.
import { useMemo, useState } from "react";

import { Dialog } from "../../ui/Dialog";

export interface RigChannel {
  channel: string;
  value: number;
}

interface Props {
  channels: readonly RigChannel[];
  /** Channels the clip already keys (left out). */
  keyed: ReadonlySet<string>;
  onPick: (channel: RigChannel) => void;
  onClose: () => void;
}

export function AddCurve({ channels, keyed, onPick, onClose }: Props) {
  const [search, setSearch] = useState("");
  const free = useMemo(() => {
    const needle = search.trim().toLowerCase();
    return channels.filter((c) => !keyed.has(c.channel) && c.channel.toLowerCase().includes(needle));
  }, [channels, keyed, search]);
  return (
    <Dialog label="Add Curve" onCancel={onClose} actions={<button onClick={onClose}>Cancel</button>}>
      <input
        autoFocus
        type="search"
        aria-label="Search channels"
        placeholder="Search channels"
        value={search}
        onChange={(e) => setSearch(e.target.value)}
      />
      <ul role="listbox" aria-label="Channels" className="cn-addcurve">
        {free.map((c) => (
          <li
            key={c.channel}
            role="option"
            aria-selected={false}
            className="cn-row"
            onClick={() => {
              onClose();
              onPick(c);
            }}
          >
            <span className="cn-row-label">{c.channel}</span>
          </li>
        ))}
        {free.length === 0 && (
          <p className="cn-anim-empty">
            {channels.length === 0 ? "The clip has no rig with animatable controls." : "Every channel is keyed."}
          </p>
        )}
      </ul>
    </Dialog>
  );
}
