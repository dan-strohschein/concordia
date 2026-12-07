// A card in the material's layer graph (M18 18.25): the graph editor's look with layer
// pins. A layer shows its colour and finish; a blend or coverage its amount; the output the surface.
import { Handle, Position, type Node, type NodeProps } from "@xyflow/react";
import { createContext, useContext } from "react";

import { Icon } from "../icons/Icon";
import { linearToHex } from "../inspector/math";
import { formatNumber } from "../inspector/fields";
import { INPUTS, titleOf, type CardData } from "./graphModel";

/** What a card can ask of its graph. */
export const CardActions = createContext<{ remove: (name: string) => void }>({ remove: () => undefined });

const FAMILY = { Output: "output", Slab: "layer" } as const;

function Pin({ side, id, label }: { side: "in" | "out"; id: string; label: string }) {
  return (
    <div className="cn-graph-pin" data-side={side}>
      <Handle
        type={side === "in" ? "target" : "source"}
        position={side === "in" ? Position.Left : Position.Right}
        id={id}
        className="cn-port"
        data-side={side}
        data-type="layer"
        style={{ "--pin": "var(--t-layer)" } as React.CSSProperties}
      />
      <span>{label}</span>
    </div>
  );
}

const num = (v: unknown, fallback: number) => formatNumber(typeof v === "number" ? v : fallback);

/** The card's one-line summary of its settings. */
function Summary({ data }: { data: CardData }) {
  const v = data.value;
  if (data.variant === "Slab") {
    const colour = Array.isArray(v["base_color"]) ? (v["base_color"] as number[]) : [0.8, 0.8, 0.8];
    return (
      <div className="cn-mat-card-summary">
        <span className="cn-mat-swatch" style={{ background: linearToHex(colour) }} />
        <span>
          rough {num(v["roughness"], 0.5)} · metal {num(v["metallic"], 0)}
        </span>
      </div>
    );
  }
  if (data.variant === "Horizontal") return <div className="cn-mat-card-summary">mix {num(v["mix"], 0.5)}</div>;
  if (data.variant === "Coverage") return <div className="cn-mat-card-summary">coverage {num(v["coverage"], 1)}</div>;
  return null;
}

export function MaterialCard({ data }: NodeProps<Node<CardData>>) {
  const { remove } = useContext(CardActions);
  const output = data.variant === "Output";
  const family = output ? FAMILY.Output : data.variant === "Slab" ? FAMILY.Slab : "operator";
  return (
    <div
      className="cn-graph-node cn-mat-card"
      data-testid={`material-card-${data.name}`}
      data-family={family}
      data-state={data.refused ? "invalid" : "idle"}
      data-loose={data.loose}
      title={data.loose ? "Not connected to the output: not saved yet" : undefined}
      style={{ "--node": `var(--n-${family})` } as React.CSSProperties}
    >
      <div className="cn-graph-node-title">
        <span className="cn-graph-node-name">{output ? "Output" : data.name}</span>
        {!output && <span className="cn-mat-card-kind">{titleOf(data.variant)}</span>}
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
        {output && <Pin side="in" id="surface" label="surface" />}
        {data.variant !== "Output" &&
          data.variant !== "Slab" &&
          INPUTS[data.variant].map((pin) => <Pin key={pin} side="in" id={pin} label={pin} />)}
        {!output && <Pin side="out" id="out" label="layer" />}
      </div>
      <Summary data={data} />
    </div>
  );
}
