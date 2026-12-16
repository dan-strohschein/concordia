// A State Machine's nodes (M20 20.13): a state is a rounded box whose border starts a transition
// (drag from the rim to another state) and whose body selects, drags and, on a double-click, opens
// its pose graph; Entry is the small node whose one arrow names the start state.
import { Handle, Position, useConnection, type Node, type NodeProps } from "@xyflow/react";
import { createContext, useContext } from "react";

import { Icon } from "../icons/Icon";
import { LiveContext } from "./livePreview";
import "../ui/styles";
import type { StateData } from "./machineModel";

/** What a state can ask of its machine's graph. */
export const MachineActions = createContext<{
  open: (state: string) => void;
  remove: (state: string) => void;
  select: (transition: number) => void;
}>({ open: () => undefined, remove: () => undefined, select: () => undefined });

/** The rim a transition is dragged from, and (while one is drawn) the body it lands on. */
function Rims({ id }: { id: string }) {
  const connecting = useConnection((c) => c.inProgress && c.fromNode.id !== id);
  return (
    <>
      <Handle type="source" position={Position.Right} className="cn-state-rim" title="Drag to another state" />
      <Handle
        type="target"
        position={Position.Left}
        className="cn-state-landing"
        isConnectableStart={false}
        style={{ pointerEvents: connecting ? "all" : "none" }}
      />
    </>
  );
}

export function StateCard({ id, data, selected }: NodeProps<Node<StateData>>) {
  const { open, remove } = useContext(MachineActions);
  const report = useContext(LiveContext)?.nodes[data.machine];
  // The last preview's state: playing, or fading out of a cross-fade.
  const live = report?.current === data.name ? "active" : report?.previous === data.name ? "fading" : undefined;
  return (
    <div
      className="cn-state"
      data-live={live}
      data-testid={`state-${data.name}`}
      data-selected={selected === true}
      data-start={data.start}
      data-state={data.problems.length > 0 ? "invalid" : "idle"}
      title={data.problems.length > 0 ? data.problems.join("\n") : "Double-click to open its graph"}
      onDoubleClick={() => open(data.name)}
    >
      <Rims id={id} />
      <div className="cn-state-body">
        <div className="cn-state-title">
          <Icon name="person" size={12} />
          <span>{data.name}</span>
          <button
            aria-label={`delete state ${data.name}`}
            className="nodrag cn-graph-node-delete"
            onClick={() => remove(data.name)}
          >
            <Icon name="close" size={10} />
          </button>
        </div>
        <div className="cn-state-plays">{data.node === "" ? "plays nothing yet" : data.node}</div>
      </div>
    </div>
  );
}

export function EntryCard() {
  return (
    <div
      className="cn-state cn-state-entry"
      data-testid="state-Entry"
      title="Drag from Entry to a state to start there"
    >
      <Handle type="source" position={Position.Right} className="cn-state-rim" />
      <div className="cn-state-body">
        <div className="cn-state-title">
          <Icon name="play" size={12} />
          <span>Entry</span>
        </div>
      </div>
    </div>
  );
}
