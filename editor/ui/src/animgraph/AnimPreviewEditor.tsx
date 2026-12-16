// The Anim Preview Editor (M20 20.14, ADR-0422), as in Unreal: the graph's variables with preview
// values (a slider for a Float, a field for an Int, a box for a Bool, Fire for a Trigger) that drive
// the live viewport without being saved, and Apply to Defaults, which saves them as one edit. Play,
// pause and restart sit at its top.
import { useState } from "react";

import { Icon } from "../icons/Icon";
import { Button } from "../ui/Button";
import { type AnimGraph, type AnimGraphEdit, parameterKind } from "./graphModel";
import { defaultsEdits, type LiveValues, valueOf } from "./livePreview";

interface Props {
  graph: AnimGraph;
  live: LiveValues;
  onLive: (name: string, value: number | boolean) => void;
  onFire: (name: string) => void;
  playing: boolean;
  onPlaying: (playing: boolean) => void;
  onRestart: () => void;
  apply: (edits: AnimGraphEdit[]) => void;
  /** Seconds the preview has played since it started. */
  time?: number | undefined;
}

/** A slider's range for a Float: 0..1, widened to hold the value and its default. */
export function sliderRange(value: number, fallback: number): { min: number; max: number } {
  const lo = Math.min(value, fallback);
  const hi = Math.max(value, fallback);
  return { min: Math.min(0, Math.floor(lo)), max: Math.max(1, Math.ceil(hi * 2)) };
}

export function AnimPreviewEditor(props: Props) {
  const { graph, live, onLive, onFire, playing, onPlaying, onRestart, apply, time } = props;
  const edits = defaultsEdits(graph, live);
  const names = Object.keys(graph.parameters).sort((a, b) => a.localeCompare(b));
  return (
    <div className="cn-preview-editor">
      <div className="cn-preview-editor-bar">
        <Button
          aria-label={playing ? "Pause" : "Play"}
          title={playing ? "Pause the preview" : "Play the preview"}
          onClick={() => onPlaying(!playing)}
        >
          <Icon name={playing ? "pause" : "play"} size={12} />
        </Button>
        <Button
          aria-label="Restart"
          title="Start over: variables at their defaults, every node at its start"
          onClick={onRestart}
        >
          <Icon name="toFront" size={12} />
        </Button>
        {time !== undefined && (
          <span className="cn-anim-dim-text" aria-label="Preview time">
            {time.toFixed(2)} s
          </span>
        )}
        <span className="cn-anim-spacer" />
        <Button
          disabled={edits.length === 0}
          title="Save these values as the variables' defaults"
          onClick={() => apply(edits)}
        >
          Apply to Defaults
        </Button>
      </div>
      {names.length === 0 && <p className="cn-anim-hint">The graph has no variables: add one in My Blueprint.</p>}
      <ul className="cn-preview-editor-rows">
        {names.map((name) => {
          const p = graph.parameters[name];
          if (p === undefined) return null;
          const kind = parameterKind(p);
          const value = valueOf(p, live[name]);
          const changed = kind !== "Trigger" && value !== valueOf(p, undefined);
          return (
            <li key={name} className="cn-preview-editor-row" data-changed={changed}>
              <span className="cn-preview-editor-name">{name}</span>
              {kind === "Float" && (
                <FloatInput
                  name={name}
                  value={value as number}
                  fallback={valueOf(p, undefined) as number}
                  onChange={(v) => onLive(name, v)}
                />
              )}
              {kind === "Int" && (
                <input
                  type="number"
                  step={1}
                  aria-label={name}
                  value={value as number}
                  onChange={(e) => e.target.value !== "" && onLive(name, Math.round(Number(e.target.value)))}
                />
              )}
              {kind === "Bool" && (
                <input
                  type="checkbox"
                  aria-label={name}
                  checked={value as boolean}
                  onChange={(e) => onLive(name, e.target.checked)}
                />
              )}
              {kind === "Trigger" && (
                <Button aria-label={`Fire ${name}`} onClick={() => onFire(name)}>
                  Fire
                </Button>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/** A Float's slider and exact field; the slider's range holds the field's value. */
function FloatInput(props: { name: string; value: number; fallback: number; onChange: (v: number) => void }) {
  const { name, value, fallback, onChange } = props;
  // The range is fixed while dragging (a range that followed the thumb would run away from it).
  const [range, setRange] = useState(() => sliderRange(value, fallback));
  const shown = value < range.min || value > range.max ? sliderRange(value, fallback) : range;
  const step = (shown.max - shown.min) / 200;
  return (
    <span className="cn-preview-editor-float">
      <input
        type="range"
        aria-label={`${name} slider`}
        min={shown.min}
        max={shown.max}
        step={step}
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
        onPointerUp={() => setRange(sliderRange(value, fallback))}
      />
      <input
        type="number"
        aria-label={name}
        step={0.1}
        value={Number(value.toFixed(3))}
        onChange={(e) => {
          const v = Number(e.target.value);
          if (e.target.value !== "" && Number.isFinite(v)) onChange(v);
        }}
      />
    </span>
  );
}
