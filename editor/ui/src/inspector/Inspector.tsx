// The Inspector dock: one collapsible section per component, generated from the engine's schemas.
import { useCallback, useEffect, useMemo, useState } from "react";

import { Coalescer } from "../engine/coalesce";

import { JsonRpcError } from "../api/client";
import type { EditorSession } from "../engine/session";
import { Icon } from "../icons/Icon";
import "../ui/styles";
import { AddComponent } from "./AddComponent";
import { removeComponent } from "./components";
import { ValueEditor } from "./fields";
import { MaterialInspector } from "./MaterialInspector";
import { RigFileInspector, isRigFile } from "./RigFileInspector";
import { RigInstanceEditor } from "./RigInstanceEditor";
import { label, widgetFor, type Widget } from "./widgets";

interface Section {
  name: string;
  value: unknown;
  widget: Widget;
}

async function load(session: EditorSession, entity: string): Promise<Section[]> {
  const data = await session.entity(entity);
  const names = Object.keys(data.components).sort();
  return Promise.all(
    names.map(async (name) => {
      const schema = (await session.schema(name)) as Record<string, unknown>;
      const defs = (schema["$defs"] as Record<string, unknown> | undefined) ?? {};
      return { name, value: data.components[name], widget: widgetFor(schema, defs) };
    }),
  );
}

/** Shows the selected file (a material or a rig) if there is one, otherwise the selected entity's components. */
export function Inspector(props: { session: EditorSession; entity: string | undefined; file?: string | undefined }) {
  if (props.file === undefined) return <EntityInspector session={props.session} entity={props.entity} />;
  return isRigFile(props.file) ? (
    <RigFileInspector key={props.file} session={props.session} path={props.file} />
  ) : (
    <MaterialInspector key={props.file} session={props.session} path={props.file} />
  );
}

function EntityInspector({ session, entity }: { session: EditorSession; entity: string | undefined }) {
  const [sections, setSections] = useState<Section[]>([]);
  const [error, setError] = useState<string>();
  // Something that came into the game while it plays isn't in the scene.
  const [notInScene, setNotInScene] = useState<string>();
  // Coalesced: a drag's stream of change events costs two fetches, not one per event.
  const loader = useMemo(
    () =>
      new Coalescer(async () => {
        if (entity === undefined) return;
        await load(session, entity).then(
          (next) => {
            setSections(next);
            setNotInScene(undefined);
          },
          (e: unknown) => {
            if (e instanceof JsonRpcError && e.kind === "EntityNotFound") setNotInScene(entity);
            else setError(String(e));
          },
        );
      }),
    [session, entity],
  );
  const refresh = useCallback(() => loader.request(), [loader]);
  useEffect(refresh, [refresh]);
  useEffect(
    () =>
      session.onEvent((event) => {
        const touched = Array.isArray(event["entities"]) && entity !== undefined && event["entities"].includes(entity);
        if (touched || event.topic === "scene") refresh();
      }),
    [session, entity, refresh],
  );
  if (entity === undefined) return <p style={{ opacity: 0.6, padding: 8 }}>Select an entity.</p>;
  if (notInScene === entity)
    return (
      <p style={{ opacity: 0.6, padding: 8 }}>
        The game made this while playing. Its settings aren't in the scene, so they don't show here.
      </p>
    );
  const commit = (name: string) => (value: unknown) => {
    session.setComponent(entity, name, value).then(refresh, (e: unknown) => setError(String(e)));
  };
  const remove = (name: string) => (e: React.MouseEvent) => {
    e.preventDefault(); // a button in <summary> would otherwise toggle the section
    removeComponent(session, entity, name).catch((err: unknown) => setError(String(err)));
  };
  return (
    <div style={{ padding: 4 }}>
      {error && (
        <p role="alert" style={{ color: "var(--c-plasma)" }}>
          {error}
        </p>
      )}
      {sections.map((s) => (
        <details key={s.name} open role="group" aria-label={s.name} style={{ marginBottom: 6 }}>
          <summary className="cn-section">
            <span>{s.name}</span>
            <button
              type="button"
              aria-label={`Remove ${s.name}`}
              title="Remove Component"
              className="cn-iconbtn"
              data-effect="edge"
              onClick={remove(s.name)}
            >
              <Icon name="close" size={12} />
            </button>
          </summary>
          <div style={{ padding: "4px 6px" }}>
            {s.name === "RigInstance" ? (
              <RigInstanceEditor
                session={session}
                entity={entity}
                value={s.value}
                widget={s.widget}
                onCommit={commit(s.name)}
                onError={setError}
              />
            ) : (
              <ValueEditor label={label(s.name)} value={s.value} widget={s.widget} onCommit={commit(s.name)} />
            )}
          </div>
        </details>
      ))}
      <AddComponent session={session} entity={entity} present={sections.map((s) => s.name)} onError={setError} />
    </div>
  );
}
