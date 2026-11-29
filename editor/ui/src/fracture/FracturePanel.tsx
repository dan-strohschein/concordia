// The Fracture panel (M8 8.10c): for a selected mesh, cut a recipe (`fracture.generate`) and make
// the entity breakable in one undo step; then preview its pieces pushed apart by the Explode slider
// (`destruction.preview`) and pick the engine-drawn layers: pieces, bonds by strength, cluster
// levels, the strain heat map in play and fields.
import { useCallback, useEffect, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { LAYERS, PATTERNS, layersOn, patternFor, recipePath, type LayerId, type PatternKind } from "./fracture";

interface Props {
  session: EditorSession;
  selected: string | undefined;
  /** The destruction layers the viewport should draw. */
  onLayers: (layers: string[]) => void;
}

/** What the panel needs of the selected entity. */
interface Target {
  id: string;
  name: string | undefined;
  mesh: string;
  breakable: boolean;
}

const row: React.CSSProperties = { display: "flex", alignItems: "center", gap: 6, padding: "2px 8px" };

/** The selected entity, when it has a mesh to fracture. */
function useTarget(session: EditorSession, selected: string | undefined): [Target | undefined, () => void] {
  const [target, setTarget] = useState<Target>();
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let live = true;
    const load = async (): Promise<Target | undefined> => {
      if (selected === undefined) return undefined;
      const c = (await session.entity(selected)).components;
      const mesh = (c["MeshRenderer"] as { mesh?: unknown } | undefined)?.mesh;
      if (typeof mesh !== "string") return undefined;
      const name = typeof c["Name"] === "string" ? c["Name"] : undefined;
      return { id: selected, name, mesh, breakable: c["Breakable"] !== undefined };
    };
    load().then(
      (t) => live && setTarget(t),
      () => live && setTarget(undefined),
    );
    return () => {
      live = false;
    };
  }, [session, selected, tick]);
  return [target, useCallback(() => setTick((t) => t + 1), [])];
}

export function FracturePanel({ session, selected, onLayers }: Props) {
  const [target, reload] = useTarget(session, selected);
  const [kind, setKind] = useState<PatternKind>("Uniform");
  const [count, setCount] = useState(8);
  const [seed, setSeed] = useState(1);
  const [explode, setExplode] = useState(0);
  const [on, setOn] = useState<ReadonlySet<LayerId>>(new Set());
  const [error, setError] = useState<string>();

  useEffect(() => {
    onLayers(target === undefined ? [] : layersOn(on));
  }, [onLayers, target, on]);
  useEffect(
    () => () => {
      onLayers([]);
    },
    [onLayers],
  );
  const preview = useCallback(
    (value: number) =>
      session.call("destruction.preview", { explode: value }).then(
        () => setError(undefined),
        (e: unknown) => setError(String(e)),
      ),
    [session],
  );
  useEffect(
    () =>
      session.onEvent((event) => {
        if (event.topic === "edit" && on.size > 0) void preview(explode);
      }),
    [session, on, explode, preview],
  );
  if (target === undefined) return null;

  const toggle = (id: LayerId, value: boolean) =>
    setOn((old) => {
      const next = new Set(old);
      if (value) next.add(id);
      else next.delete(id);
      return next;
    });
  const fracture = async () => {
    const path = recipePath(target.name, target.id);
    const { txn } = await session.call<{ txn: string }>("txn.begin", { label: "fracture", actor: EDITOR_ACTOR });
    try {
      await session.call("fracture.generate", {
        mesh: target.mesh,
        pattern: patternFor(kind, count),
        seed,
        path,
        actor: EDITOR_ACTOR,
      });
      if (!target.breakable) {
        await session.setComponent(target.id, "Breakable", { recipe: path, anchors: [], impact_radius: 1 });
      }
      await session.call("txn.commit", { txn, actor: EDITOR_ACTOR });
    } catch (e) {
      await session.call("txn.abort", { txn, actor: EDITOR_ACTOR }).catch(() => undefined);
      throw e;
    }
    reload();
    await preview(explode);
  };
  const slide = (value: number) => {
    setExplode(value);
    toggle("fracture_pieces", true);
    void preview(value);
  };
  return (
    <section aria-label="Fracture" style={{ paddingBottom: 6 }}>
      <div style={{ padding: "3px 8px", background: "#2d2d2d", fontWeight: 600 }}>Fracture</div>
      <div style={row}>
        <select aria-label="Pattern" value={kind} onChange={(e) => setKind(e.target.value as PatternKind)}>
          {PATTERNS.map((p) => (
            <option key={p} value={p}>
              {p}
            </option>
          ))}
        </select>
        <label>
          {kind === "Uniform" ? "Cells" : "Slices"}
          <input
            aria-label="Cells"
            type="number"
            min={1}
            max={512}
            value={count}
            onChange={(e) => setCount(Math.max(1, Math.round(Number(e.target.value) || 1)))}
            style={{ width: 48 }}
          />
        </label>
        <label>
          Seed
          <input
            aria-label="Seed"
            type="number"
            min={0}
            value={seed}
            onChange={(e) => setSeed(Math.max(0, Math.round(Number(e.target.value) || 0)))}
            style={{ width: 48 }}
          />
        </label>
        <button type="button" onClick={() => fracture().catch((e: unknown) => setError(String(e)))}>
          Fracture
        </button>
      </div>
      {target.breakable && (
        <>
          <div style={row}>
            <span>Explode</span>
            <input
              aria-label="Explode"
              type="range"
              min={0}
              max={2}
              step={0.05}
              value={explode}
              onChange={(e) => slide(Number(e.target.value))}
              style={{ flex: 1 }}
            />
            <span style={{ width: 32 }}>{explode.toFixed(2)}</span>
          </div>
          <div style={{ ...row, flexWrap: "wrap" }}>
            {LAYERS.map((l) => (
              <label key={l.id}>
                <input
                  type="checkbox"
                  checked={on.has(l.id)}
                  onChange={(e) => {
                    toggle(l.id, e.target.checked);
                    if (e.target.checked && l.id !== "destruction_strain" && l.id !== "fields") void preview(explode);
                  }}
                />
                {l.label}
              </label>
            ))}
          </div>
        </>
      )}
      {error !== undefined && (
        <p role="alert" style={{ color: "#e88", padding: "0 8px" }}>
          {error}
        </p>
      )}
    </section>
  );
}
