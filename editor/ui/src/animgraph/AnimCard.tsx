// A card in the Animation Blueprint's AnimGraph (M20 20.12): the graph editor's node look (the
// `cn-graph-node` classes GraphNode and MaterialCard share) with pose pins. Each card says what it
// plays: a Sequence Player its clip, a blend its parameter, a state machine its states.
import { Handle, Position, type Node, type NodeProps } from "@xyflow/react";
import { createContext, useContext } from "react";

import { LiveContext } from "./livePreview";

import { Icon } from "../icons/Icon";
import "../ui/styles";
import { type CardData, clipLabel, LABELS, variantOf } from "./graphModel";

/** What a card can ask of its graph. */
export const AnimCardActions = createContext<{ remove: (name: string) => void }>({ remove: () => undefined });

function Pin({ side, id, label }: { side: "in" | "out"; id: string; label: string }) {
  return (
    <div className="cn-graph-pin" data-side={side}>
      <Handle
        type={side === "in" ? "target" : "source"}
        position={side === "in" ? Position.Left : Position.Right}
        id={id}
        className="cn-port"
        data-side={side}
        data-type="pose"
        style={{ "--pin": "var(--t-pose)" } as React.CSSProperties}
      />
      <span>{label}</span>
    </div>
  );
}

/** A pin's label: `inputs/2` → `Pose 2`; the free one at the end → `+ Add pin`. */
function pinLabel(pin: string, last: boolean, list: boolean): string {
  const slot = /^inputs\/(\d+)$/.exec(pin);
  if (slot === null)
    return pin === "a" ? "A" : pin === "b" ? "B" : pin === "base" ? "Base Pose" : pin === "shot" ? "Shot" : "Pose";
  return list && last ? "+ Add pin" : `Pose ${slot[1]}`;
}

/** The card's one-line summary of what it plays. */
function summary(data: CardData): string | undefined {
  if (data.node === undefined) return undefined;
  const [variant, f] = variantOf(data.node);
  const param = (key: string) => (typeof f[key] === "string" && f[key] !== "" ? (f[key] as string) : "—");
  switch (variant) {
    case "Clip":
      return `${clipLabel(String(f["clip"] ?? ""))}${f["looping"] === false ? "" : " · loop"}`;
    case "Blend2":
      return `by ${param("amount")}`;
    case "TimeScale":
      return `× ${param("scale")}`;
    case "TimeSeek":
      return `seek ${param("seek_request")}`;
    case "OneShot":
      return `on ${param("request")}`;
    case "Transition":
      return `by ${param("select")}`;
    case "StateMachine": {
      const states = Object.keys((f["states"] ?? {}) as object);
      return states.length === 0 ? "no states" : states.join(" · ");
    }
    default:
      return undefined;
  }
}

const FAMILY: Record<string, string> = {
  Output: "output",
  Clip: "player",
  StateMachine: "machine",
};

export function AnimCard({ data, selected }: NodeProps<Node<CardData>>) {
  const { remove } = useContext(AnimCardActions);
  const live = useContext(LiveContext);
  const output = data.variant === "Output";
  // The weight this node played with in the last preview (none before the first, or if it didn't play).
  const weight = live === undefined || output ? undefined : (live.weights[data.name] ?? 0);
  const family = FAMILY[data.variant] ?? "blend";
  const list = data.variant === "BlendN" || data.variant === "Transition";
  const line = summary(data);
  return (
    <div
      className="cn-graph-node cn-anim-card"
      data-testid={`anim-card-${data.name}`}
      data-family={family}
      data-selected={selected === true}
      data-state={data.problems.length > 0 ? "invalid" : "idle"}
      data-loose={data.loose}
      data-live={weight === undefined ? undefined : weight > 0}
      title={
        data.problems.length > 0
          ? data.problems.join("\n")
          : data.loose
            ? "Not connected to the Output Pose: it never plays"
            : undefined
      }
      style={{ "--node": `var(--n-${family})`, "--weight": weight ?? 0 } as React.CSSProperties}
    >
      <div className="cn-graph-node-title">
        <Icon
          name={
            output ? "person" : data.variant === "StateMachine" ? "graph" : data.variant === "Clip" ? "play" : "blend"
          }
          size={12}
        />
        <span className="cn-graph-node-name">{data.name}</span>
        {weight !== undefined && weight > 0 && (
          <span className="cn-anim-card-weight" aria-label={`${data.name} weight`}>
            {Math.round(weight * 100)}%
          </span>
        )}
        {!output && <span className="cn-anim-card-kind">{LABELS[data.variant as keyof typeof LABELS]}</span>}
        {!output && (
          <button
            aria-label={`delete ${data.name}`}
            className="nodrag cn-graph-node-delete"
            onClick={() => remove(data.name)}
          >
            <Icon name="close" size={10} />
          </button>
        )}
      </div>
      <div className="cn-graph-pins">
        {output && <Pin side="in" id="pose" label="Result" />}
        {data.pins.map((pin, i) => (
          <Pin key={pin} side="in" id={pin} label={pinLabel(pin, i === data.pins.length - 1, list)} />
        ))}
        {!output && <Pin side="out" id="pose" label="Pose" />}
      </div>
      {line !== undefined && <div className="cn-anim-card-summary">{line}</div>}
      {data.problems.length > 0 && (
        <div className="cn-anim-card-problem" role="note">
          {data.problems[0]}
        </div>
      )}
    </div>
  );
}
