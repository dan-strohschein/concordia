// The material editor's controls (ADR-0385): sliders, colour swatches, toggles and texture slots
// built from the engine's schema. A drag reports each value through `onLive` (the preview follows)
// and commits once when it ends; anything unusual falls back to the Inspector's editors.
import { useEffect, useRef, useState } from "react";

import { FILE_DRAG_TYPE } from "../files/FileSystem";
import type { ProjectFile } from "../files/tree";
import { formatNumber, ValueEditor } from "../inspector/fields";
import { hexToLinear, linearToHex } from "../inspector/math";
import { defaultValue, type Field, type Widget } from "../inspector/widgets";
import { Icon } from "../icons/Icon";
import { DraftField } from "../ui/Field";
import { useChooseImage } from "./ImageChooser";

export interface LiveProps {
  label: string;
  value: unknown;
  widget: Widget;
  /** A value while a gesture runs (preview only). */
  onLive: (value: unknown) => void;
  /** The gesture's final value (saved). */
  onCommit: (value: unknown) => void;
}

/** How long arrow keys rest before their burst saves. */
const KEY_REST_MS = 400;

/** Sliders suit short ranges; wide ones (emission up to 10⁶) get a number box. */
const SLIDER_SPAN = 10;

/** A slider and its number: dragging is live, letting go commits. */
function Slider({
  label,
  value,
  min,
  max,
  onLive,
  onCommit,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  onLive: (n: number) => void;
  onCommit: (n: number) => void;
}) {
  // The gesture's start and latest value: live values flow back in as `value`, so the commit
  // compares with where the drag began.
  const [gesture, setGesture] = useState<{ from: number; to: number }>();
  const shown = gesture?.to ?? value;
  const keys = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const end = () => {
    clearTimeout(keys.current);
    if (gesture !== undefined && gesture.to !== gesture.from) onCommit(gesture.to);
    setGesture(undefined);
  };
  // Arrow keys: a burst of presses is one change, saved once the keys rest.
  const endSoon = () => {
    clearTimeout(keys.current);
    keys.current = setTimeout(end, KEY_REST_MS);
  };
  useEffect(() => () => clearTimeout(keys.current), []);
  return (
    <div className="cn-mat-slider">
      <input
        type="range"
        aria-label={label}
        min={min}
        max={max}
        step={(max - min) / 1000}
        value={shown}
        onChange={(e) => {
          const n = Number(e.target.value);
          setGesture((g) => ({ from: g?.from ?? value, to: n }));
          onLive(n);
        }}
        onPointerUp={end}
        onKeyUp={endSoon}
        onBlur={end}
      />
      <DraftField
        label={`${label} value`}
        shown={formatNumber(shown)}
        parse={(t) => {
          const n = Number(t);
          return t.trim() !== "" && Number.isFinite(n) && n >= min && n <= max ? n : undefined;
        }}
        onCommit={(n) => onCommit(n as number)}
      />
    </div>
  );
}

const asNumbers = (value: unknown, length: number): number[] =>
  Array.from({ length }, (_, i) => (Array.isArray(value) && typeof value[i] === "number" ? value[i] : 0));

/** A colour swatch (the system picker; live while it is open) and, for RGBA, an alpha slider. */
function Colour({
  label,
  value,
  alpha,
  onLive,
  onCommit,
}: {
  label: string;
  value: number[];
  alpha: boolean;
  onLive: (v: number[]) => void;
  onCommit: (v: number[]) => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const last = useRef<number[] | undefined>(undefined);
  // React's onChange is the input event; the picker's `change` (closing it) is the commit.
  useEffect(() => {
    const el = input.current;
    if (el === null) return;
    const done = () => {
      if (last.current !== undefined) onCommit(last.current);
      last.current = undefined;
    };
    el.addEventListener("change", done);
    return () => el.removeEventListener("change", done);
  }, [onCommit]);
  const withRgb = (hex: string) => [...hexToLinear(hex), ...value.slice(3)];
  return (
    <div className="cn-mat-colour">
      <input
        ref={input}
        type="color"
        aria-label={label}
        value={linearToHex(value)}
        onChange={(e) => {
          last.current = withRgb(e.target.value);
          onLive(last.current);
        }}
      />
      <span className="cn-mat-hex">{linearToHex(value).toUpperCase()}</span>
      {alpha && (
        <Slider
          label={`${label} alpha`}
          value={value[3] ?? 1}
          min={0}
          max={1}
          onLive={(a) => onLive([...value.slice(0, 3), a])}
          onCommit={(a) => onCommit([...value.slice(0, 3), a])}
        />
      )}
    </div>
  );
}

/** A texture slot: the asset reference, set by typing or by dropping an image from the FileSystem dock. */
function TextureSlot({ label, value, onCommit }: { label: string; value: unknown; onCommit: (v: unknown) => void }) {
  const [over, setOver] = useState(false);
  const [refused, setRefused] = useState<string>();
  const choose = useChooseImage();
  const browse = () => {
    setRefused(undefined);
    choose?.().then(
      (reference) => reference !== undefined && onCommit(reference),
      (e: unknown) => setRefused(e instanceof Error ? e.message : String(e)),
    );
  };
  const text = typeof value === "string" ? value : "";
  return (
    <div
      className="cn-mat-texture"
      data-over={over}
      onDragOver={(e) => {
        if (!e.dataTransfer.types.includes(FILE_DRAG_TYPE)) return;
        e.preventDefault();
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        setOver(false);
        const data = e.dataTransfer.getData(FILE_DRAG_TYPE);
        if (data === "") return;
        e.preventDefault();
        const file = JSON.parse(data) as ProjectFile;
        if (file.kind === "image" && file.asset !== null) onCommit(`asset:${file.asset}`);
      }}
    >
      <DraftField
        label={label}
        shown={text}
        placeholder="drop an image here"
        parse={(t) => (t.trim() === "" ? null : t.trim())}
        onCommit={onCommit}
      />
      {choose !== undefined && (
        <button className="cn-mat-browse" aria-label={`Choose ${label}`} title="Choose an image file" onClick={browse}>
          <Icon name="file" size={13} />
        </button>
      )}
      {text !== "" && (
        <button aria-label={`Clear ${label}`} onClick={() => onCommit(null)}>
          Clear
        </button>
      )}
      {refused !== undefined && (
        <span role="alert" className="cn-mat-error">
          {refused}
        </span>
      )}
    </div>
  );
}

/** One row: the label, then its control. */
export function LiveRow({
  field,
  value,
  onLive,
  onCommit,
}: {
  field: Field;
  value: unknown;
  onLive: (v: unknown) => void;
  onCommit: (v: unknown) => void;
}) {
  return (
    <div className="cn-mat-row" title={field.doc}>
      <span className="cn-mat-label">{field.label}</span>
      <LiveValue label={field.label} value={value} widget={field.widget} onLive={onLive} onCommit={onCommit} />
    </div>
  );
}

/** Struct rows: each field edited in place. */
function Fields({
  fields,
  value,
  onLive,
  onCommit,
}: {
  fields: Field[];
  value: unknown;
  onLive: (v: unknown) => void;
  onCommit: (v: unknown) => void;
}) {
  const obj = (typeof value === "object" && value !== null ? value : {}) as Record<string, unknown>;
  const set = (name: string, v: unknown) => ({ ...obj, [name]: v });
  return (
    <div className="cn-mat-fields">
      {fields.map((f) => (
        <LiveRow
          key={f.name}
          field={f}
          value={obj[f.name]}
          onLive={(v) => onLive(set(f.name, v))}
          onCommit={(v) => onCommit(set(f.name, v))}
        />
      ))}
    </div>
  );
}

/** The control for one value. */
export function LiveValue({ label, value, widget, onLive, onCommit }: LiveProps) {
  switch (widget.kind) {
    case "number":
      if (widget.min !== undefined && widget.max !== undefined && widget.max - widget.min <= SLIDER_SPAN)
        return (
          <Slider
            label={label}
            value={typeof value === "number" ? value : widget.min}
            min={widget.min}
            max={widget.max}
            onLive={onLive}
            onCommit={onCommit}
          />
        );
      return <ValueEditor label={label} value={value} widget={widget} onCommit={onCommit} />;
    case "color":
      return (
        <Colour
          label={label}
          value={asNumbers(value, widget.alpha ? 4 : 3)}
          alpha={widget.alpha}
          onLive={onLive}
          onCommit={onCommit}
        />
      );
    case "bool":
      return (
        <label className="cn-mat-toggle">
          <input
            type="checkbox"
            aria-label={label}
            checked={value === true}
            onChange={(e) => onCommit(e.target.checked)}
          />
        </label>
      );
    case "option":
      if (widget.inner.kind === "asset") return <TextureSlot label={label} value={value} onCommit={onCommit} />;
      return value === null || value === undefined ? (
        <button className="cn-mat-add" onClick={() => onCommit(defaultValue(widget.inner))}>
          {`Add ${label}`}
        </button>
      ) : (
        <div className="cn-mat-option">
          <LiveValue label={label} value={value} widget={widget.inner} onLive={onLive} onCommit={onCommit} />
          <button className="cn-mat-remove" onClick={() => onCommit(null)}>
            {`Remove ${label}`}
          </button>
        </div>
      );
    case "asset":
      return <TextureSlot label={label} value={value} onCommit={onCommit} />;
    case "struct":
      return <Fields fields={widget.fields} value={value} onLive={onLive} onCommit={onCommit} />;
    default:
      return <ValueEditor label={label} value={value} widget={widget} onCommit={onCommit} />;
  }
}
