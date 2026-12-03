// The Inspector's RigInstance widget (M12 12.13b): the component's own fields, then every control
// of its rig grouped by the space each declares. A control's value uses the reflected RigValue
// widget and is sent as one component.patch of `controls.<name>`; unset controls show the value
// the rig gives them now (rig.evaluate).
import { useEffect, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { Rows, ValueEditor } from "./fields";
import { groupBySpace, parseControls, parseControlValues, type ControlSummary } from "./rig";
import type { Field, Widget } from "./widgets";

/** The rig's controls and their values now. */
interface Controls {
  controls: ControlSummary[];
  values: Record<string, unknown>;
}

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

async function load(session: EditorSession, entity: string, rig: string): Promise<Controls> {
  const controls = parseControls(await session.call("rig.validate", { rig }));
  // A rig that can't be solved yet still lists its controls, without values.
  const values = await session
    .call("rig.evaluate", { entity })
    .then(parseControlValues)
    .catch(() => ({}));
  return { controls, values };
}

/** The widget `controls` maps its values with, from RigInstance's reflected schema. */
function controlWidget(fields: readonly Field[]): Widget {
  const controls = fields.find((f) => f.name === "controls")?.widget;
  return controls?.kind === "map" ? controls.value : { kind: "json" };
}

export function RigInstanceEditor(props: {
  session: EditorSession;
  entity: string;
  value: unknown;
  widget: Widget;
  onCommit: (value: unknown) => void;
  onError: (message: string) => void;
}) {
  const { session, entity, value, widget, onCommit, onError } = props;
  const instance = isObject(value) ? value : {};
  const rig = typeof instance["rig"] === "string" ? instance["rig"] : undefined;
  const set = isObject(instance["controls"]) ? instance["controls"] : {};
  const [loaded, setLoaded] = useState<Controls>();
  const fields = widget.kind === "struct" ? widget.fields : [];
  // Reload when the component changes: a drag or an agent's edit moves the evaluated values.
  const shown = JSON.stringify(value);
  useEffect(() => {
    if (rig === undefined) return;
    load(session, entity, rig).then(setLoaded, (e: unknown) => onError(String(e)));
  }, [session, entity, rig, shown, onError]);
  const patch = (name: string) => (control: unknown) => {
    session
      .call("component.patch", {
        entity,
        component: "RigInstance",
        patch: { controls: { [name]: control } },
        actor: EDITOR_ACTOR,
      })
      .catch((e: unknown) => onError(String(e)));
  };
  const valueWidget = controlWidget(fields);
  return (
    <>
      <Rows fields={fields.filter((f) => f.name !== "controls")} value={value} onCommit={onCommit} />
      {loaded === undefined ? (
        <p style={{ opacity: 0.6 }}>Loading controls…</p>
      ) : (
        groupBySpace(loaded.controls).map((group) => (
          <details key={group.label} open role="group" aria-label={`${group.label} controls`}>
            <summary style={{ padding: "2px 0", cursor: "pointer" }}>{group.label}</summary>
            {group.controls.map((c) => (
              <div key={c.name} role="group" aria-label={c.name} style={{ padding: "2px 0 2px 8px" }}>
                <span style={{ opacity: 0.8 }}>
                  {c.name}
                  {set[c.name] === undefined && <em style={{ opacity: 0.6 }}> (rig value)</em>}
                </span>
                <ValueEditor
                  label={c.name}
                  value={set[c.name] ?? loaded.values[c.name]}
                  widget={valueWidget}
                  onCommit={patch(c.name)}
                />
              </div>
            ))}
          </details>
        ))
      )}
    </>
  );
}
