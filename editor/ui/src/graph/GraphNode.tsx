// One node in the graph panel: its op, typed pins as handles, editable constants on unlinked
// inputs, inline diagnostics and who last changed it (M4 4.11a, K6–K7).
import { Handle, Position, type NodeProps, type Node } from "@xyflow/react";
import { createContext, useContext, useState } from "react";

import { RoleBadge } from "../studio/RoleBadge";
import { Icon } from "../icons/Icon";
import "../ui/styles";
import {
  handle,
  kindOfType,
  literalText,
  parseLiteral,
  takesConstant,
  type GraphEdit,
  type NodeData,
  type PinDef,
} from "./model";

/** What a node can do: the panel applies its edits. */
export interface GraphActions {
  apply: (edits: GraphEdit[]) => void;
  roleColor: (actor: string) => string | undefined;
}

export const GraphActionsContext = createContext<GraphActions>({ apply: () => {}, roleColor: () => undefined });

function ErrorMark({ node, pin, messages }: { node: string; pin: string; messages: string[] | undefined }) {
  if (messages === undefined || messages.length === 0) return null;
  return (
    <span data-testid={`pin-error-${node}-${pin}`} title={messages.join("\n")} className="cn-graph-error">
      ●
    </span>
  );
}

/** An unlinked input's constant, applied on Enter or blur when it parses as the pin's type. What is
 * typed shows only until it is applied: from then on the field shows the graph's own value. */
function ConstantField({ node, pin, text }: { node: string; pin: PinDef; text: string }) {
  const { apply } = useContext(GraphActionsContext);
  const [typed, setTyped] = useState<string>();
  const [bad, setBad] = useState(false);
  const commit = () => {
    if (typed === undefined) return;
    const literal = typed === text ? undefined : parseLiteral(typed, pin.ty);
    setBad(typed !== text && literal === undefined);
    if (typed !== text && literal === undefined) return;
    setTyped(undefined);
    if (literal !== undefined) apply([{ SetValue: { node, pin: pin.name, value: literal } }]);
  };
  return (
    <input
      aria-label={`${node} ${pin.name}`}
      aria-invalid={bad}
      value={typed ?? text}
      placeholder={pin.ty}
      onChange={(e) => setTyped(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => (e.key === "Enter" ? commit() : undefined)}
      className="nodrag cn-graph-const"
    />
  );
}

/** One pin row: inputs on the left edge, outputs on the right; the ring's colour is the pin's type. */
function PinRow({
  side,
  id,
  name,
  ty,
  children,
}: {
  side: "in" | "out";
  id: string;
  name: string;
  ty?: string;
  children?: React.ReactNode;
}) {
  return (
    <div className="cn-graph-pin" data-side={side} title={ty}>
      <Handle
        type={side === "in" ? "target" : "source"}
        position={side === "in" ? Position.Left : Position.Right}
        id={id}
        className="cn-port"
        data-side={side}
        data-type={kindOfType(ty ?? "")}
        style={{ "--pin": `var(--t-${kindOfType(ty ?? "")})` } as React.CSSProperties}
      />
      <span>{name}</span>
      {children}
    </div>
  );
}

export function GraphNode({ id, data }: NodeProps<Node<NodeData>>) {
  const { apply, roleColor } = useContext(GraphActionsContext);
  const def = data.def;
  const invalid = Object.keys(data.problems).length > 0 || def === undefined;
  const linked = (pin: string) => {
    const input = data.inputs[pin];
    return input !== undefined && "Link" in input;
  };
  const agent = data.author?.startsWith("agent:") === true;
  const family = { "--node": `var(--n-${data.family})` } as React.CSSProperties;
  return (
    <div
      data-testid={`graph-node-${id}`}
      aria-invalid={invalid}
      title={def?.docs}
      className="cn-graph-node"
      data-family={data.family}
      data-agent={agent}
      data-state={invalid ? "invalid" : data.executed ? "ran" : "idle"}
      style={family}
    >
      <div className="cn-graph-node-title">
        <span className="cn-graph-node-name">{data.op}</span>
        <ErrorMark node={id} pin="" messages={data.problems[""] ?? (def === undefined ? ["unknown op"] : undefined)} />
        <button
          aria-label={`delete ${id}`}
          className="nodrag cn-graph-node-delete"
          onClick={() => apply([{ RemoveNode: { id } }])}
        >
          <Icon name="close" size={10} />
        </button>
      </div>
      <div className="cn-graph-pins">
        {def?.exec_in.map((pin) => (
          <PinRow key={`xi${pin}`} side="in" id={handle.execIn(pin)} name={pin} ty="exec" />
        ))}
        {def?.inputs.map((pin) => (
          <PinRow
            key={`i${pin.name}`}
            side="in"
            id={handle.input(pin.name)}
            name={pin.name}
            ty={data.types.inputs[pin.name] ?? pin.ty}
          >
            {!linked(pin.name) && takesConstant(pin.ty) && (
              // Keyed by the value: a change from elsewhere (an undo, an agent) resets the field.
              <ConstantField
                key={literalText(data.inputs[pin.name])}
                node={id}
                pin={pin}
                text={literalText(data.inputs[pin.name])}
              />
            )}
            <ErrorMark node={id} pin={pin.name} messages={data.problems[pin.name]} />
          </PinRow>
        ))}
        {def?.exec_out.map((pin) => (
          <PinRow key={`xo${pin}`} side="out" id={handle.execOut(pin)} name={pin} ty="exec" />
        ))}
        {def?.outputs.map((pin) => (
          <PinRow
            key={`o${pin.name}`}
            side="out"
            id={handle.output(pin.name)}
            name={pin.name}
            ty={data.types.outputs[pin.name] ?? pin.ty}
          />
        ))}
      </div>
      {data.author !== undefined && (
        <div data-testid={`author-${id}`} className="cn-graph-node-author" data-agent={agent}>
          <RoleBadge actor={data.author} color={roleColor(data.author)} />
        </div>
      )}
    </div>
  );
}
