// The material editor's settings (ADR-0385): the surface (alpha, culling, depth, unlit), then the chosen
// layer's fields in sections, every control live on the preview while it moves.
import type { Field, Widget } from "../inspector/widgets";
import { LiveRow } from "./LiveField";
import {
  groupFields,
  layerNames,
  layerOf,
  slangParameters,
  withLayer,
  withSlangParameter,
  type MaterialJson,
} from "./model";

interface Props {
  material: MaterialJson;
  /** The `Material` struct's widget (its surface fields). */
  materialWidget: Widget;
  /** A layer's (`Slab`) widget. */
  layerWidget: Widget;
  layer: string;
  onLayer: (name: string) => void;
  onLive: (material: MaterialJson) => void;
  onCommit: (material: MaterialJson) => void;
  /** Header actions (Edit in Graph). */
  actions?: React.ReactNode;
}

const SURFACE = ["alpha_mode", "cull", "depth_test", "depth_write", "unlit"];

export const fieldsOf = (widget: Widget): Field[] => (widget.kind === "struct" ? widget.fields : []);

/** The material's surface settings (alpha, culling, depth, unlit). */
export function SurfaceRows({
  material,
  materialWidget,
  onLive,
  onCommit,
}: {
  material: MaterialJson;
  materialWidget: Widget;
  onLive: (material: MaterialJson) => void;
  onCommit: (material: MaterialJson) => void;
}) {
  const set = (name: string, value: unknown): MaterialJson => ({ ...material, [name]: value });
  return (
    <>
      {fieldsOf(materialWidget)
        .filter((f) => SURFACE.includes(f.name))
        .map((f) => (
          <LiveRow
            key={f.name}
            field={f}
            value={material[f.name]}
            onLive={(v) => onLive(set(f.name, v))}
            onCommit={(v) => onCommit(set(f.name, v))}
          />
        ))}
    </>
  );
}

export function MaterialSettings(props: Props) {
  const { material, materialWidget, layerWidget, layer, onLayer, onLive, onCommit, actions } = props;
  const layers = layerNames(material);
  const operators = Object.keys(material.nodes).length - layers.length;
  return (
    <div className="cn-mat-settings" aria-label="Material settings">
      <div className="cn-mat-settings-bar">
        {layers.length > 1 ? (
          <label className="cn-mat-layer">
            <span>Layer</span>
            <select aria-label="Layer" className="cn-field" value={layer} onChange={(e) => onLayer(e.target.value)}>
              {layers.map((name) => (
                <option key={name}>{name}</option>
              ))}
            </select>
          </label>
        ) : (
          <span className="cn-mat-layer-name">{layer}</span>
        )}
        <span style={{ flex: 1 }} />
        {actions}
      </div>
      {operators > 0 && (
        <p className="cn-mat-note">
          {layers.length} layers combined by {operators} {operators === 1 ? "operator" : "operators"}: Edit in Graph
          shows how.
        </p>
      )}
      <details className="cn-mat-group" open>
        <summary>Surface</summary>
        <SurfaceRows material={material} materialWidget={materialWidget} onLive={onLive} onCommit={onCommit} />
      </details>
      <SlangRows material={material} onLive={onLive} onCommit={onCommit} />
      <LayerGroups material={material} layerWidget={layerWidget} layer={layer} onLive={onLive} onCommit={onCommit} />
    </div>
  );
}

/** A Slang material's source file and the parameters its header declares (M21 21.14a). */
export function SlangRows({
  material,
  onLive,
  onCommit,
}: {
  material: MaterialJson;
  onLive: (material: MaterialJson) => void;
  onCommit: (material: MaterialJson) => void;
}) {
  const slang = slangParameters(material);
  if (slang === undefined) return null;
  return (
    <details className="cn-mat-group" open aria-label="Slang">
      <summary>Slang</summary>
      <p className="cn-mat-note">
        Source <code>{slang.file}</code>
      </p>
      {slang.parameters.map(({ field, kind, value }) => (
        <LiveRow
          key={field.name}
          field={field}
          value={value}
          onLive={(v) => onLive(withSlangParameter(material, field.name, kind, v))}
          onCommit={(v) => onCommit(withSlangParameter(material, field.name, kind, v))}
        />
      ))}
    </details>
  );
}

/** Layer `layer`'s fields in sections (Base, Detail maps, …). */
export function LayerGroups({
  material,
  layerWidget,
  layer,
  onLive,
  onCommit,
}: {
  material: MaterialJson;
  layerWidget: Widget;
  layer: string;
  onLive: (material: MaterialJson) => void;
  onCommit: (material: MaterialJson) => void;
}) {
  const slab = layerOf(material, layer);
  if (slab === undefined) return null;
  const set = (name: string, value: unknown): MaterialJson => withLayer(material, layer, { ...slab, [name]: value });
  return (
    <>
      {groupFields(fieldsOf(layerWidget)).map((group) => (
        <details key={group.title} className="cn-mat-group" open={group.open}>
          <summary>{group.title}</summary>
          {group.fields.map((f) => (
            <LiveRow
              key={f.name}
              field={f}
              value={slab[f.name]}
              onLive={(v) => onLive(set(f.name, v))}
              onCommit={(v) => onCommit(set(f.name, v))}
            />
          ))}
        </details>
      ))}
    </>
  );
}
