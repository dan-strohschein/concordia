// The Garment paint panel (M8 8.10c), laid out as the author drew it: garment, map, mode, value,
// radius, falloff, mirror, the map's legend, Undo and Fill all. While it shows, the viewport's left
// button paints with a `PaintBrush`; the engine tints the garment and draws the ring
// (`garment_paint`), and every stroke is one undoable `cloth.paint` transaction.
import { useEffect, useMemo, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import {
  FALLOFFS,
  MAPS,
  MODES,
  formatValue,
  legendEnd,
  legendGradient,
  type Falloff,
  type Legend,
  type MapName,
  type Mode,
} from "./brush";
import { PaintBrush, type BrushSettings } from "./stroke";

interface Props {
  session: EditorSession;
  selected: string | undefined;
  /** The brush the viewport paints with while the panel shows (undefined: none). */
  onTool: (tool: PaintBrush | undefined) => void;
}

/** A wearer and its garment file. */
interface Wearer {
  id: string;
  garment: string;
}

const row: React.CSSProperties = { display: "flex", alignItems: "center", gap: 6, padding: "2px 8px" };
const name: React.CSSProperties = { width: 56, opacity: 0.8 };
const fileName = (path: string) => path.split("/").at(-1) ?? path;

const garmentOf = (components: Record<string, unknown> | undefined): string | undefined => {
  const worn = components?.["WornGarment"] as { garment?: unknown } | undefined;
  return typeof worn?.garment === "string" ? worn.garment : undefined;
};

/** Every wearer in the edit world, by entity. */
function useWearers(session: EditorSession, selected: string | undefined): Wearer[] | undefined {
  const [wearers, setWearers] = useState<Wearer[]>();
  useEffect(() => {
    let live = true;
    const load = async () => {
      if (selected === undefined) return [];
      const picked = garmentOf((await session.entity(selected)).components);
      if (picked === undefined) return [];
      const rows = await session.call<{ rows: { id: string; components: Record<string, unknown> }[] }>("query.run", {
        with: ["WornGarment"],
        select: ["WornGarment"],
        limit: 1000,
      });
      const others = rows.rows.flatMap((r) => {
        const garment = garmentOf(r.components);
        return garment === undefined || r.id === selected ? [] : [{ id: r.id, garment }];
      });
      return [{ id: selected, garment: picked }, ...others];
    };
    load().then(
      (w) => live && setWearers(w),
      () => live && setWearers([]),
    );
    return () => {
      live = false;
    };
  }, [session, selected]);
  return wearers;
}

export function GarmentPaint({ session, selected, onTool }: Props) {
  const wearers = useWearers(session, selected);
  const first = wearers?.[0];
  return first === undefined || wearers === undefined ? null : (
    <PaintControls key={first.id} session={session} wearers={wearers} onTool={onTool} />
  );
}

function PaintControls({
  session,
  wearers,
  onTool,
}: {
  session: EditorSession;
  wearers: Wearer[];
  onTool: Props["onTool"];
}) {
  const brush = useMemo(() => new PaintBrush(session), [session]);
  const [entity, setEntity] = useState(wearers[0]?.id ?? "");
  const [map, setMap] = useState<MapName>("max_distance");
  const [mode, setMode] = useState<Mode>("Paint");
  const [value, setValue] = useState(0.1);
  const [radius, setRadius] = useState(0.15);
  const [falloff, setFalloff] = useState<Falloff>("Smooth");
  const [mirror, setMirror] = useState(true);
  const [legend, setLegend] = useState<Legend>();
  const [error, setError] = useState<string>();
  const garment = wearers.find((w) => w.id === entity)?.garment ?? "";

  const settings = useMemo<BrushSettings>(
    () => ({ entity, map, mode, value, radius, falloff, mirror }),
    [entity, map, mode, value, radius, falloff, mirror],
  );
  const tint = useMemo(() => ({ entity, map, radius, mirror }), [entity, map, radius, mirror]);
  useEffect(() => {
    onTool(brush);
    return () => {
      onTool(undefined);
      void brush.off();
    };
  }, [brush, onTool]);
  useEffect(() => {
    brush.update(settings);
  }, [brush, settings]);
  useEffect(() => {
    brush.show(tint).then(setLegend, (e: unknown) => setError(String(e)));
  }, [brush, tint]);
  useEffect(
    () =>
      session.onEvent((event) => {
        if (event.topic === "edit" || event.topic === "asset") void brush.refresh();
      }),
    [session, brush],
  );

  const run = (method: string, params: Record<string, unknown>) =>
    session.call(method, { ...params, actor: EDITOR_ACTOR }).then(
      () => setError(undefined),
      (e: unknown) => setError(String(e)),
    );
  const low = legend?.low ?? 0;
  const high = legend?.high ?? 1;
  const unit = legend?.unit ?? "";
  return (
    <section aria-label="Garment paint" style={{ paddingBottom: 6 }}>
      <div style={{ padding: "3px 8px", background: "#2d2d2d", fontWeight: 600 }}>Garment paint</div>
      <div style={row}>
        <span style={name}>Garment</span>
        <select aria-label="Garment" value={entity} onChange={(e) => setEntity(e.target.value)}>
          {wearers.map((w) => (
            <option key={w.id} value={w.id}>
              {fileName(w.garment)}
            </option>
          ))}
        </select>
      </div>
      <div style={row}>
        <span style={name}>Map</span>
        <select aria-label="Map" value={map} onChange={(e) => setMap(e.target.value as MapName)}>
          {MAPS.map((m) => (
            <option key={m} value={m}>
              {m}
            </option>
          ))}
        </select>
      </div>
      <div role="radiogroup" aria-label="Mode" style={{ ...row, flexWrap: "wrap" }}>
        <span style={name}>Mode</span>
        {MODES.map((m) => (
          <label key={m} style={m === "Smooth" ? { marginLeft: 62 } : undefined}>
            <input type="radio" name="paint-mode" checked={mode === m} onChange={() => setMode(m)} />
            {m}
          </label>
        ))}
      </div>
      <NumberRow label="Value" value={value} min={low} max={high} unit={unit} onChange={setValue} />
      <NumberRow label="Radius" value={radius} min={0.01} max={0.5} unit="m" onChange={setRadius} />
      <div style={row}>
        <span style={name}>Falloff</span>
        <select aria-label="Falloff" value={falloff} onChange={(e) => setFalloff(e.target.value as Falloff)}>
          {FALLOFFS.map((f) => (
            <option key={f.id} value={f.id}>
              {f.label}
            </option>
          ))}
        </select>
      </div>
      <div style={row}>
        <span style={name}>Mirror</span>
        <label>
          <input type="checkbox" checked={mirror} onChange={(e) => setMirror(e.target.checked)} />X axis
        </label>
      </div>
      {legend && <LegendBar legend={legend} />}
      <div style={row}>
        <button type="button" onClick={() => void run("txn.undo", {})}>
          Undo
        </button>
        <button
          type="button"
          onClick={() => void run("cloth.set_map", { path: garment, map, value: { Uniform: value } })}
        >
          Fill all
        </button>
      </div>
      {error !== undefined && (
        <p role="alert" style={{ color: "#e88", padding: "0 8px" }}>
          {error}
        </p>
      )}
    </section>
  );
}

/** A number box and a slider for one setting, the box showing its unit beside it. */
function NumberRow(props: {
  label: string;
  value: number;
  min: number;
  max: number;
  unit: string;
  onChange: (v: number) => void;
}) {
  const { label, value, min, max, unit, onChange } = props;
  const set = (text: string) => {
    const v = Number(text);
    if (Number.isFinite(v)) onChange(v);
  };
  return (
    <div style={row}>
      <span style={name}>{label}</span>
      <input
        aria-label={label}
        type="number"
        step={0.01}
        value={value}
        title={formatValue(value, unit)}
        onChange={(e) => set(e.target.value)}
        style={{ width: 56 }}
      />
      <span style={{ opacity: 0.7 }}>{unit}</span>
      <input
        aria-label={`${label} slider`}
        type="range"
        min={min}
        max={max}
        step={0.005}
        value={value}
        onChange={(e) => set(e.target.value)}
        style={{ flex: 1 }}
      />
    </div>
  );
}

/** The map's legend: its range under a bar of its tint, with what each end means. */
function LegendBar({ legend }: { legend: Legend }) {
  return (
    <div data-testid="paint-legend" style={{ padding: "2px 8px" }}>
      <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
        <span>{legendEnd(legend.low, legend.unit)}</span>
        <span style={{ flex: 1, height: 10, background: legendGradient(legend) }} />
        <span>{legendEnd(legend.high, legend.unit)}</span>
      </div>
      <div style={{ display: "flex", justifyContent: "space-between", opacity: 0.7 }}>
        <span>{legend.low_label === "" ? "" : `(${legend.low_label})`}</span>
        <span>{legend.high_label === "" ? "" : `(${legend.high_label})`}</span>
      </div>
    </div>
  );
}
