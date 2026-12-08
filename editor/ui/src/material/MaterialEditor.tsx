// The material tab (ADR-0385): the preview on the left, the settings on the right. Moving a
// control previews the draft; letting go saves it with `material.edit`, one undo step. The tab
// follows the file: an undo, an agent's change or the graph tab's edit reloads it.
import { useCallback, useEffect, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { ImageChooserProvider } from "./ImageChooser";
import { loadMaterial, reason, type Loaded } from "./load";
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

export function MaterialEditor({ session, path, shown, actions }: Props) {
  const [loaded, setLoaded] = useState<Loaded>();
  /** The draft being moved or refused by the engine (shown instead of the saved material). */
  const [draft, setDraft] = useState<MaterialJson>();
  const [error, setError] = useState<string>();
  const [layer, setLayer] = useState<string>();
  const [view, setView] = useState<PreviewView>(DEFAULT_VIEW);

  // A re-read updates what is saved and keeps a draft being moved or refused.
  const refresh = useCallback(() => {
    loadMaterial(session, path).then(setLoaded, (e: unknown) => setError(reason(e)));
  }, [session, path]);
  useEffect(refresh, [refresh]);
  // Edit events don't name files (an unimported file has no asset event): any edit re-reads.
  useEffect(
    () =>
      session.onEvent((event) => {
        if (event.topic === "edit" || (event.topic === "asset" && event["path"] === path)) refresh();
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
    <ImageChooserProvider session={session}>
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
    </ImageChooserProvider>
  );
}
