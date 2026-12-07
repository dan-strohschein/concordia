// The material tab (ADR-0385): the preview on the left, the settings on the right. Moving a
// control previews the draft; letting go saves it with `material.edit`, one undo step. The tab
// follows the file: an undo, an agent's change or the graph tab's edit reloads it.
import { useCallback, useEffect, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { widgetFor, type Widget } from "../inspector/widgets";
import { MaterialPreview } from "./MaterialPreview";
import { MaterialSettings } from "./MaterialSettings";
import { DEFAULT_VIEW, layerNames, type MaterialJson, type PreviewView } from "./model";

interface Props {
  session: EditorSession;
  path: string;
  shown: boolean;
  /** Header actions for the settings (Edit in Graph). */
  actions?: React.ReactNode;
}

interface Loaded {
  material: MaterialJson;
  migrated: boolean;
  materialWidget: Widget;
  layerWidget: Widget;
}

async function load(session: EditorSession, path: string): Promise<Loaded> {
  const [read, schema] = await Promise.all([
    session.call<{ material: MaterialJson; migrated: boolean }>("material.get", { path }),
    session.schema("Material") as Promise<Record<string, unknown>>,
  ]);
  const defs = (schema["$defs"] as Record<string, unknown> | undefined) ?? {};
  return {
    material: read.material,
    migrated: read.migrated,
    materialWidget: widgetFor(schema, defs),
    layerWidget: widgetFor(defs["Slab"], defs),
  };
}

const reason = (e: unknown): string => (e instanceof Error ? e.message : String(e));

export function MaterialEditor({ session, path, shown, actions }: Props) {
  const [loaded, setLoaded] = useState<Loaded>();
  /** The draft being moved or refused by the engine (shown instead of the saved material). */
  const [draft, setDraft] = useState<MaterialJson>();
  const [error, setError] = useState<string>();
  const [layer, setLayer] = useState<string>();
  const [view, setView] = useState<PreviewView>(DEFAULT_VIEW);

  const refresh = useCallback(() => {
    load(session, path).then(
      (l) => {
        setLoaded(l);
        setDraft(undefined);
      },
      (e: unknown) => setError(reason(e)),
    );
  }, [session, path]);
  useEffect(refresh, [refresh]);
  useEffect(
    () =>
      session.onEvent((event) => {
        if (event.topic === "asset" && event["path"] === path) refresh();
      }),
    [session, path, refresh],
  );

  if (loaded === undefined) return <p className="cn-mat-loading">{error ?? "Opening…"}</p>;

  const material = draft ?? loaded.material;
  const layers = layerNames(material);
  const shownLayer = layer !== undefined && layers.includes(layer) ? layer : (layers[0] ?? material.root);
  const commit = (next: MaterialJson) => {
    setDraft(next);
    session.call("material.edit", { path, material: next, actor: EDITOR_ACTOR }).then(
      () => {
        setLoaded((l) => (l === undefined ? l : { ...l, material: next, migrated: false }));
        setDraft(undefined);
        setError(undefined);
      },
      (e: unknown) => setError(reason(e)),
    );
  };
  return (
    <div className="cn-mat" aria-label={`Material: ${path}`}>
      <MaterialPreview session={session} material={material} view={view} onView={setView} shown={shown} />
      <div className="cn-mat-side">
        <div className="cn-mat-title">
          <span className="cn-mat-path">{path}</span>
          {draft !== undefined && error !== undefined && (
            <button
              onClick={() => {
                setDraft(undefined);
                setError(undefined);
              }}
            >
              Revert
            </button>
          )}
        </div>
        {loaded.migrated && (
          <p className="cn-mat-note">An M1 material: the first change saves it as a layered material.</p>
        )}
        {error !== undefined && (
          <p role="alert" className="cn-mat-error">
            {error}
          </p>
        )}
        <MaterialSettings
          material={material}
          materialWidget={loaded.materialWidget}
          layerWidget={loaded.layerWidget}
          layer={shownLayer}
          onLayer={setLayer}
          onLive={setDraft}
          onCommit={commit}
          actions={actions}
        />
      </div>
    </div>
  );
}
