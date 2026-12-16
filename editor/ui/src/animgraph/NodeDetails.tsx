// A node's Details (M20 20.12, ADR-0422): its name, then its fields from the engine's `AnimNode`
// schema (`inspector/widgets.ts`), less the pins the wires set. Fields that name a parameter pick
// from the graph's parameters of the right kind; a Sequence Player's clip picks from the project's
// clips. Each change is one `animgraph.apply`.
import { LiveRow } from "../material/LiveField";
import { fieldsOf } from "../material/MaterialSettings";
import { DraftField } from "../ui/Field";
import type { Widget } from "../inspector/widgets";
import "../ui/styles";
import {
  type AnimGraph,
  type AnimGraphEdit,
  type AnimNode,
  clipLabel,
  isName,
  LABELS,
  PIN_FIELDS,
  parameterKind,
  variantOf,
} from "./graphModel";

/** Fields naming a parameter, and the kind it must be. */
const PARAMETER_FIELDS: Record<string, "Float" | "Int" | "Trigger"> = {
  amount: "Float",
  scale: "Float",
  seek_request: "Float",
  select: "Int",
  request: "Trigger",
  abort: "Trigger",
  fade_out_request: "Trigger",
};

interface Props {
  graph: AnimGraph;
  name: string;
  /** The `AnimNode` schema's widget (its variants' fields). */
  nodeWidget: Widget;
  /** Clips a Sequence Player can play. */
  clips: readonly string[];
  apply: (edits: AnimGraphEdit[]) => void;
  onRenamed: (to: string) => void;
}

export function NodeDetails({ graph, name, nodeWidget, clips, apply, onRenamed }: Props) {
  const node = graph.nodes[name];
  if (node === undefined) return <p className="cn-anim-hint">Select a node or a variable.</p>;
  const [variant, fields] = variantOf(node);
  const set = (key: string, value: unknown) => {
    const next = { [variant]: { ...fields, [key]: value } } as unknown as AnimNode;
    apply([{ SetNode: { name, node: next } }]);
  };
  const inner = nodeWidget.kind === "variant" ? nodeWidget.variants.find((v) => v.name === variant)?.inner : undefined;
  const rows = inner === undefined ? [] : fieldsOf(inner).filter((f) => !PIN_FIELDS.includes(f.name));
  const parameters = (kind: string) =>
    Object.entries(graph.parameters)
      .filter(([, p]) => parameterKind(p) === kind)
      .map(([n]) => n);
  return (
    <div className="cn-anim-details" aria-label={`Node ${name}`}>
      <div className="cn-anim-section">{LABELS[variant]}</div>
      <label className="cn-anim-setting">
        <span>Name</span>
        <DraftField
          label="Node Name"
          shown={name}
          parse={(t) => {
            const to = t.trim();
            return isName(to) && !(to in graph.nodes) && !(to in graph.parameters) ? to : undefined;
          }}
          onCommit={(to) => {
            apply([{ RenameNode: { name, to: String(to) } }]);
            onRenamed(String(to));
          }}
        />
      </label>
      {variant === "Clip" && (
        <label className="cn-anim-setting" title="The animation this Sequence Player plays">
          <span>Sequence</span>
          <select
            aria-label="Sequence"
            value={String(fields["clip"] ?? "")}
            onChange={(e) => set("clip", e.target.value)}
          >
            {[...new Set([String(fields["clip"] ?? ""), ...clips])].map((c) => (
              <option key={c} value={c}>
                {clipLabel(c)}
              </option>
            ))}
          </select>
        </label>
      )}
      {variant === "BlendN" && (
        <WeightRows
          weights={(fields["weights"] as string[] | undefined) ?? []}
          options={parameters("Float")}
          onChange={(weights) => set("weights", weights)}
        />
      )}
      {rows.map((f) => {
        if (f.name === "clip" || f.name === "weights") return null;
        const kind = PARAMETER_FIELDS[f.name];
        if (kind !== undefined)
          return (
            <ParameterPick
              key={f.name}
              label={f.label}
              doc={f.doc}
              value={typeof fields[f.name] === "string" ? (fields[f.name] as string) : ""}
              options={parameters(kind)}
              kind={kind}
              optional={f.optional}
              onChange={(v) => set(f.name, v)}
            />
          );
        return (
          <LiveRow
            key={f.name}
            field={f}
            value={fields[f.name]}
            onLive={() => undefined}
            onCommit={(v) => set(f.name, v)}
          />
        );
      })}
    </div>
  );
}

/** A field naming a parameter: a pick from the graph's parameters of `kind`. */
export function ParameterPick(props: {
  label: string;
  doc: string;
  value: string;
  options: string[];
  kind: string;
  optional: boolean;
  onChange: (value: string | null) => void;
}) {
  const { label, doc, value, options, kind, optional, onChange } = props;
  const missing = value !== "" && !options.includes(value);
  return (
    <label className="cn-anim-setting" title={doc}>
      <span>{label}</span>
      <select
        aria-label={label}
        aria-invalid={value === "" ? !optional : missing}
        value={value}
        onChange={(e) => onChange(e.target.value === "" ? (optional ? null : "") : e.target.value)}
      >
        <option value="">{optional ? "None" : `Choose a ${kind} variable`}</option>
        {missing && <option value={value}>{value} (missing)</option>}
        {[...options]
          .sort((x, y) => x.localeCompare(y))
          .map((o) => (
            <option key={o} value={o}>
              {o}
            </option>
          ))}
      </select>
    </label>
  );
}

/** A Blend Multi's weights: one float parameter per input pose. */
function WeightRows({
  weights,
  options,
  onChange,
}: {
  weights: string[];
  options: string[];
  onChange: (weights: string[]) => void;
}) {
  return (
    <>
      {weights.map((w, i) => (
        <ParameterPick
          key={i}
          label={`Pose ${i} Weight`}
          doc={`The float variable that weighs pose ${i}`}
          value={w}
          options={options}
          kind="Float"
          optional={false}
          onChange={(v) => onChange(weights.map((x, j) => (j === i ? (v ?? "") : x)))}
        />
      ))}
    </>
  );
}
