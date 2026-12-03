// The Inspector for a `.rig.ron` (M12 12.13b), as MaterialInspector is for materials: the rig's
// problems, controls, parameters and units from rig.read, each edited with the widget reflected
// from rig.apply's schema and saved as one structured edit through rig.apply (one undo step).
// An edit the engine refuses changes nothing and its reasons are shown. Render with `key={path}`.
import { useCallback, useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";
import { ValueEditor } from "./fields";
import { applyRig, parseRead, type RigDiagnostic, type RigEdit, type RigModel } from "./rig";
import { widgetFor, type Widget } from "./widgets";

/** Whether `path` is a rig file. */
export const isRigFile = (path: string): boolean => path.endsWith(".rig.ron");

/** The widgets for a rig's parts, from rig.apply's reflected params. */
interface Widgets {
  control: Widget;
  param: Widget;
  unit: Widget;
}

interface Loaded {
  rig: RigModel | null;
  diagnostics: RigDiagnostic[];
  widgets: Widgets;
}

async function widgets(session: EditorSession): Promise<Widgets> {
  const schema = (await session.schema("rig.apply")) as { params?: { $defs?: Record<string, unknown> } };
  const defs = schema.params?.$defs ?? {};
  const of = (name: string) => widgetFor({ $ref: `#/$defs/${name}` }, defs);
  return { control: of("Control"), param: of("RigValue"), unit: of("Unit") };
}

async function load(session: EditorSession, path: string): Promise<Loaded> {
  const [read, shown] = await Promise.all([session.call("rig.read", { path }).then(parseRead), widgets(session)]);
  return { ...read, widgets: shown };
}

/** The engine's reason, without the JSON-RPC wrapping. */
const reason = (e: unknown): string => (e instanceof Error ? e.message : String(e));

const describe = (diagnostics: readonly RigDiagnostic[]): string =>
  diagnostics.map((d) => `${d.path}: ${d.message}`).join("\n");

export function RigFileInspector({ session, path }: { session: EditorSession; path: string }) {
  const [loaded, setLoaded] = useState<Loaded>();
  const [error, setError] = useState<string>();
  const refresh = useCallback(() => {
    load(session, path).then(setLoaded, (e: unknown) => setError(reason(e)));
  }, [session, path]);
  useEffect(refresh, [refresh]);
  useEffect(
    () =>
      session.onEvent((event) => {
        if (event.topic === "asset" && event["path"] === path) refresh();
      }),
    [session, path, refresh],
  );
  if (loaded === undefined) return <p style={{ opacity: 0.6, padding: 8 }}>{error ?? "Loading…"}</p>;
  const apply = (edit: RigEdit) => {
    applyRig(session, path, [edit]).then(
      (result) => {
        setError(result.applied ? undefined : describe(result.diagnostics));
        refresh();
      },
      (e: unknown) => setError(reason(e)),
    );
  };
  const { rig, diagnostics, widgets: w } = loaded;
  return (
    <div style={{ padding: 4 }}>
      <div style={{ background: "#333", padding: "2px 6px", display: "flex", gap: 6 }}>
        <span aria-hidden>🦴</span>
        <span style={{ flex: 1 }}>{path}</span>
      </div>
      {error !== undefined && (
        <p role="alert" style={{ color: "#f88", margin: "4px 6px", whiteSpace: "pre-wrap" }}>
          {error}
        </p>
      )}
      {diagnostics.length > 0 && (
        <ul aria-label="Problems" style={{ color: "#fc8", margin: "4px 6px", paddingLeft: 16 }}>
          {diagnostics.map((d) => (
            <li key={`${d.path} ${d.message}`}>
              {d.path}: {d.message}
            </li>
          ))}
        </ul>
      )}
      {rig === null ? (
        <p style={{ margin: "4px 6px" }}>The file doesn&apos;t parse; fix it as text.</p>
      ) : (
        <>
          <Part
            title="Controls"
            items={rig.controls}
            widget={w.control}
            onCommit={(name, control) => apply({ ReplaceControl: { name, control } } as RigEdit)}
            onRemove={(name) => apply({ RemoveControl: { name } })}
          />
          <Part
            title="Parameters"
            items={rig.params}
            widget={w.param}
            onCommit={(name, value) => apply({ SetParam: { name, value } } as RigEdit)}
            onRemove={(name) => apply({ RemoveParam: { name } })}
          />
          <Part
            title="Units"
            items={rig.units}
            widget={w.unit}
            onCommit={(name, unit) => apply({ ReplaceUnit: { name, unit } } as RigEdit)}
            onRemove={(name) => apply({ RemoveUnit: { name } })}
          />
          <p style={{ margin: "4px 6px", opacity: 0.8 }}>Forward: {rig.forward.join(" → ") || "none"}</p>
        </>
      )}
    </div>
  );
}

/** One named part of the rig (controls, parameters or units), an editor per entry. */
function Part(props: {
  title: string;
  items: Record<string, unknown>;
  widget: Widget;
  onCommit: (name: string, value: unknown) => void;
  onRemove: (name: string) => void;
}) {
  const names = Object.keys(props.items).sort();
  return (
    <details open role="group" aria-label={props.title} style={{ margin: "4px 0" }}>
      <summary style={{ background: "#2d2d2d", padding: "2px 6px", cursor: "pointer" }}>
        {props.title} ({names.length})
      </summary>
      {names.map((name) => (
        <details key={name} open role="group" aria-label={name} style={{ padding: "2px 6px" }}>
          <summary style={{ cursor: "pointer" }}>
            <span>{name}</span>
            <button
              type="button"
              aria-label={`Remove ${name}`}
              onClick={(e) => {
                e.preventDefault(); // a button in <summary> would otherwise toggle the section
                props.onRemove(name);
              }}
              style={{ float: "right" }}
            >
              ×
            </button>
          </summary>
          <ValueEditor
            label={name}
            value={props.items[name]}
            widget={props.widget}
            onCommit={(v) => props.onCommit(name, v)}
          />
        </details>
      ))}
    </details>
  );
}
