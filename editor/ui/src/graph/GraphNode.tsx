// One node in the graph panel: its op, typed pins as handles, editable constants on unlinked
// inputs, inline diagnostics and who last changed it (M4 4.11a, K6–K7).
import { Handle, Position, type NodeProps, type Node } from "@xyflow/react";
import { createContext, useContext, useState } from "react";

import { RoleBadge } from "../studio/RoleBadge";
import { Icon } from "../icons/Icon";
import "../ui/styles";
import { handle, literalText, parseLiteral, takesConstant, type GraphEdit, type NodeData, type PinDef } from "./model";

/** What a node can do: the panel applies its edits. */
export interface GraphActions {
  apply: (edits: GraphEdit[]) => void;
  roleColor: (actor: string) => string | undefined;
}

export const GraphActionsContext = createContext<GraphActions>({ apply: () => {}, roleColor: () => undefined });

function ErrorMark({ node, pin, messages }: { node: string; pin: string; messages: string[] | undefined }) {
  if (messages === undefined || messages.length === 0) return null;
  return (
    <span
      data-testid={`pin-error-${node}-${pin}`}
      title={messages.join("\n")}
      style={{ color: "var(--c-plasma)", marginLeft: 4 }}
    >
      ●
    </span>
  );
}

/** An unlinked input's constant, applied on blur when it parses as the pin's type. */
function ConstantField({ node, pin, text }: { node: string; pin: PinDef; text: string }) {
  const { apply } = useContext(GraphActionsContext);
  const [value, setValue] = useState(text);
  const [bad, setBad] = useState(false);
  const commit = () => {
    if (value === text) return;
    const literal = parseLiteral(value, pin.ty);
    setBad(literal === undefined);
    if (literal !== undefined) apply([{ SetValue: { node, pin: pin.name, value: literal } }]);
  };
  return (
    <input
      aria-label={`${node} ${pin.name}`}
      aria-invalid={bad}
      className="nodrag"
      value={value}
      placeholder={pin.ty}
      onChange={(e) => setValue(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => (e.key === "Enter" ? commit() : undefined)}
      style={{ width: 70, marginLeft: 4, fontSize: 11 }}
    />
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
  const family = { "--node": `var(--n-${data.family})` } as React.CSSProperties;
  return (
    <div
      data-testid={`graph-node-${id}`}
      aria-invalid={invalid}
      title={def?.docs}
      className="cn-graph-node"
      data-family={data.family}
      data-agent={data.author?.startsWith("agent:") === true}
      data-state={invalid ? "invalid" : data.executed ? "ran" : "idle"}
      style={family}
    >
      <div className="cn-graph-node-title">
        <strong>{data.op}</strong>
        <ErrorMark node={id} pin="" messages={data.problems[""] ?? (def === undefined ? ["unknown op"] : undefined)} />
        {data.author !== undefined && (
          <span data-testid={`author-${id}`} style={{ fontSize: 10 }}>
            <RoleBadge actor={data.author} color={roleColor(data.author)} />
          </span>
        )}
        <button
          aria-label={`delete ${id}`}
          className="nodrag cn-iconbtn"
          data-effect="edge"
          onClick={() => apply([{ RemoveNode: { id } }])}
        >
          <Icon name="close" size={10} />
        </button>
      </div>
      <div className="cn-graph-pins">
        <div>
          {def?.exec_in.map((pin) => (
            <div key={`x${pin}`} className="cn-graph-pin" data-side="in">
              <Handle
                type="target"
                position={Position.Left}
                id={handle.execIn(pin)}
                className="cn-port cn-port-exec"
                data-side="in"
              />
              {pin}
            </div>
          ))}
          {def?.inputs.map((pin) => (
            <div key={pin.name} className="cn-graph-pin" data-side="in" title={pin.ty}>
              <Handle
                type="target"
                position={Position.Left}
                id={handle.input(pin.name)}
                className="cn-port"
                data-side="in"
              />
              {pin.name}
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
            </div>
          ))}
        </div>
        <div style={{ textAlign: "right" }}>
          {def?.exec_out.map((pin) => (
            <div key={`x${pin}`} className="cn-graph-pin" data-side="out">
              {pin}
              <Handle
                type="source"
                position={Position.Right}
                id={handle.execOut(pin)}
                className="cn-port cn-port-exec"
                data-side="out"
              />
            </div>
          ))}
          {def?.outputs.map((pin) => (
            <div key={pin.name} className="cn-graph-pin" data-side="out" title={pin.ty}>
              {pin.name}
              <Handle
                type="source"
                position={Position.Right}
                id={handle.output(pin.name)}
                className="cn-port"
                data-side="out"
              />
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
