// Asset Details and Details (M20 20.5), built from the inspector's property rows. Asset Details
// shows the clip's header, editable on text clips (each change one `anim.clip_apply`); Details
// shows the selected bone: at rest, or (20.8) its pose at the playhead and its additive layer,
// whose fields drag to preview and key like Unreal's bone transform.
import type { Field } from "../inspector/widgets";
import { formatNumber, Rows } from "../inspector/fields";
import { DragNumber } from "../ui/DragNumber";
import { DraftField } from "../ui/Field";
import "../ui/styles";
import type { ClipInfo } from "./clip";
import { beginTime, type EventRow } from "./timeline/model";
import type { SkeletonBone } from "./skeleton";

/** The header fields a text clip edits (SetHeader's). */
const HEADER: Field[] = [
  {
    name: "rate",
    label: "Frame Rate",
    doc: "Frames per second",
    widget: { kind: "number", integer: true, min: 1, max: 1000 },
    optional: false,
  },
  {
    name: "frames",
    label: "Number of Frames",
    doc: "Length in frames",
    widget: { kind: "number", integer: true, min: 1 },
    optional: false,
  },
  { name: "looping", label: "Loop", doc: "Whether it loops", widget: { kind: "bool" }, optional: false },
];

interface AssetProps {
  clip: string;
  info: ClipInfo;
  /** Saves header changes (text clips): only the fields that changed. */
  onHeader?: (change: Record<string, unknown>) => void;
}

export function AssetDetails({ clip, info, onHeader }: AssetProps) {
  const facts: [string, string][] = [
    [info.kind === "text" ? "Path" : "Asset", clip],
    ["Kind", info.kind === "text" ? "Editable" : "Imported (read-only)"],
    ["Length", `${(info.frames / info.rate).toFixed(3)} s`],
    ...(info.source ? [["Source", info.source] as [string, string]] : []),
    ...(info.preview_mesh ? [["Preview Mesh", info.preview_mesh] as [string, string]] : []),
  ];
  const header = { rate: info.rate, frames: info.frames, looping: info.looping ?? true };
  return (
    <div className="cn-anim-details">
      <Facts rows={facts} />
      {info.kind === "text" && onHeader !== undefined ? (
        <Rows
          fields={HEADER}
          value={header}
          onCommit={(next) => {
            const changed = Object.fromEntries(
              Object.entries(next as Record<string, unknown>).filter(
                ([k, v]) => (header as Record<string, unknown>)[k] !== v,
              ),
            );
            if (Object.keys(changed).length > 0) onHeader(changed);
          }}
        />
      ) : (
        <Facts
          rows={[
            ["Frame Rate", `${info.rate} fps`],
            ["Number of Frames", String(info.frames)],
          ]}
        />
      )}
    </div>
  );
}

interface BoneProps {
  bone: SkeletonBone | undefined;
  parent: string | undefined;
}

const vec = (v: readonly number[] | undefined) => (v ?? []).map((n) => formatNumber(n)).join(", ");

export function BoneDetails({ bone, parent }: BoneProps) {
  if (bone === undefined) return <p className="cn-anim-empty">Select a bone or a notify.</p>;
  return (
    <div className="cn-anim-details" aria-label={`Bone ${bone.name}`}>
      <Facts
        rows={[
          ["Bone", bone.name],
          ["Parent", parent ?? "None (root)"],
          ["Translation", vec(bone.translation)],
          ["Rotation", vec(bone.rotation)],
          ["Scale", vec(bone.scale)],
        ]}
      />
    </div>
  );
}

/** A bone's local transform at one frame (Euler degrees), each part present when animated. */
export interface BonePose {
  translation?: number[] | null | undefined;
  rotation?: number[] | null | undefined;
  scale?: number[] | null | undefined;
}

/** The parts a layer adds to, and each one's value with no layer. */
export const LAYER_PARTS = [
  { part: "translation", label: "Translation", rest: 0, step: 0.01 },
  { part: "rotation", label: "Rotation", rest: 0, step: 0.5 },
  { part: "scale", label: "Scale", rest: 1, step: 0.01 },
] as const;
export type LayerPart = (typeof LAYER_PARTS)[number]["part"];
const AXES = ["x", "y", "z"] as const;

/** A layer channel's name (`<bone>.<part>.<axis>`). */
export const layerChannel = (bone: string, part: LayerPart, axis: string) => `${bone}.${part}.${axis}`;

interface LayerProps {
  bone: string;
  frame: number;
  /** The clip's motion of the bone at the playhead, layers included (undefined while read). */
  pose: BonePose | undefined;
  /** The parts the clip animates (the ones a layer can add to). */
  parts: readonly LayerPart[];
  /** Each layer channel's value at the playhead (missing: no layer). */
  values: Readonly<Record<string, number>>;
  /** Layer channels changed but not keyed. */
  previewing: ReadonlySet<string>;
  /** Imported motion: the layer can't change. */
  readOnly: boolean;
  /** A field is being dragged. */
  onLive: (channel: string, value: number) => void;
  /** A field's change is finished. */
  onValue: (channel: string, value: number) => void;
}

/** One part of a pose, short (two decimals): "…" while read, "Not animated" when the clip leaves it. */
function posePart(pose: BonePose | undefined, part: LayerPart): string {
  if (pose === undefined) return "…";
  const v = pose[part];
  return v === undefined || v === null ? "Not animated" : v.map((n) => String(Number(n.toFixed(2)))).join(", ");
}

/** The selected animated bone at the playhead: its pose and its additive layer's fields. */
export function LayerDetails(props: LayerProps) {
  const { bone, frame, pose, parts, values, previewing, readOnly, onLive, onValue } = props;
  return (
    <div className="cn-anim-details" aria-label={`Bone ${bone}`}>
      <Facts
        rows={[
          ["Bone", bone],
          ["Frame", String(frame)],
          ["Translation", posePart(pose, "translation")],
          ["Rotation (°)", posePart(pose, "rotation")],
          ["Scale", posePart(pose, "scale")],
        ]}
      />
      <div className="cn-anim-pane-title">Layer{previewing.size > 0 ? " (not keyed)" : ""}</div>
      {readOnly ? (
        <p className="cn-anim-empty">Create an editable copy to layer this bone.</p>
      ) : (
        LAYER_PARTS.filter((p) => parts.includes(p.part)).map((p) => (
          <div key={p.part} className="cn-anim-layer" role="group" aria-label={`${p.label} layer`}>
            <span>{p.part === "rotation" ? "Rotation (°)" : p.label}</span>
            <span className="cn-anim-axes">
              {AXES.map((axis) => {
                const channel = layerChannel(bone, p.part, axis);
                return (
                  <DragNumber
                    key={axis}
                    label={`${p.label} ${axis.toUpperCase()}`}
                    handle={axis.toUpperCase()}
                    value={values[channel] ?? p.rest}
                    step={p.step}
                    format={(n) => formatNumber(n)}
                    onLive={(v) => onLive(channel, v)}
                    onCommit={(v) => onValue(channel, v)}
                  />
                );
              })}
            </span>
          </div>
        ))
      )}
    </div>
  );
}

interface ChannelProps {
  channel: string;
  frame: number;
  /** Its value at the playhead (undefined while it is sampled). */
  value: number | undefined;
  /** Whether `value` is previewed, not keyed. */
  previewing: boolean;
  readOnly: boolean;
  onValue: (value: number) => void;
}

/** A control channel at the playhead: its value, which previews (or with Auto Key, keys) on change. */
export function ChannelDetails({ channel, frame, value, previewing, readOnly, onValue }: ChannelProps) {
  return (
    <div className="cn-anim-details" aria-label={`Channel ${channel}`}>
      <Facts
        rows={[
          ["Channel", channel],
          ["Frame", String(frame)],
        ]}
      />
      <label className="cn-anim-setting">
        <span>{previewing ? "Value (not keyed)" : "Value"}</span>
        {readOnly ? (
          <span>{value === undefined ? "…" : formatNumber(value)}</span>
        ) : (
          <DraftField
            label="Value"
            shown={value === undefined ? "" : formatNumber(value)}
            parse={(t) => {
              const n = Number(t);
              return t.trim() !== "" && Number.isFinite(n) ? n : undefined;
            }}
            onCommit={(n) => onValue(n as number)}
          />
        )}
      </label>
    </div>
  );
}

export function NotifyDetails({ row, rate }: { row: EventRow | undefined; rate: number }) {
  if (row === undefined) return null;
  return (
    <div className="cn-anim-details" aria-label={`Notify ${row.name}`}>
      <Facts
        rows={[
          ["Notify", row.name],
          ["Track", row.track],
          ["Frame", String(Number(row.frame.toFixed(3)))],
          ["Begin Time", `${beginTime(row.frame, rate).toFixed(3)} s`],
          ["Firing", String(row.index + 1)],
        ]}
      />
    </div>
  );
}

function Facts({ rows }: { rows: [string, string][] }) {
  return (
    <dl className="cn-anim-facts">
      {rows.map(([k, v]) => (
        <div key={k}>
          <dt>{k}</dt>
          <dd title={v}>{v}</dd>
        </div>
      ))}
    </dl>
  );
}
