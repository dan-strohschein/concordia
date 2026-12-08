// The material editor's preview (ADR-0385): `material.preview` of the current draft, one frame in
// flight at a time (the newest request replaces waiting ones), quick single frames while something
// moves and a settled one once it stops. Drag to orbit, scroll to zoom; the bar picks the shape,
// the light and the background.
import { useEffect, useMemo, useRef, useState } from "react";

import type { EditorSession } from "../engine/session";
import { FrameQueue } from "../viewport/frameQueue";
import {
  orbit,
  previewParams,
  zoom,
  type MaterialJson,
  type PreviewBackground,
  type PreviewLighting,
  type PreviewShape,
  type PreviewView,
} from "./model";

interface Props {
  session: EditorSession;
  material: MaterialJson;
  view: PreviewView;
  onView: (view: PreviewView) => void;
  /** Whether the tab shows (a hidden tab asks for nothing). */
  shown: boolean;
  /** A small preview without the switches (the graph tab's corner). */
  compact?: boolean;
}

interface Job {
  params: Record<string, unknown>;
}

/** After this long without changes, a settled (anti-aliased) frame replaces the quick ones. */
const SETTLE_MS = 180;

const CHOICES: {
  key: "shape" | "lighting" | "background";
  label: string;
  options: readonly [string, string][];
}[] = [
  {
    key: "shape",
    label: "Shape",
    options: [
      ["sphere", "Sphere"],
      ["cube", "Cube"],
      ["plane", "Plane"],
    ],
  },
  {
    key: "lighting",
    label: "Lighting",
    options: [
      ["studio", "Studio"],
      ["outdoor", "Outdoor"],
      ["night", "Night"],
    ],
  },
  {
    key: "background",
    label: "Background",
    options: [
      ["sky", "Sky"],
      ["dark", "Dark"],
      ["checker", "Checker"],
    ],
  },
];

export function MaterialPreview({ session, material, view, onView, shown, compact = false }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 512, height: 512 });
  const [src, setSrc] = useState<string>();
  const [error, setError] = useState<string>();
  const drag = useRef<{ x: number; y: number } | undefined>(undefined);
  const queue = useMemo(
    () =>
      new FrameQueue<Job>((job) =>
        session.call<{ image: { mime_type: string; data_base64: string } }>("material.preview", job.params).then(
          (r) => {
            setSrc(`data:${r.image.mime_type};base64,${r.image.data_base64}`);
            setError(undefined);
          },
          (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
        ),
      ),
    [session],
  );

  useEffect(() => {
    const el = box.current;
    if (el === null) return;
    const observer = new ResizeObserver(([entry]) => {
      const r = entry?.contentRect;
      if (r === undefined || r.width < 1 || r.height < 1) return;
      const scale = Math.min(window.devicePixelRatio || 1, 2);
      setSize({ width: Math.round(r.width * scale), height: Math.round(r.height * scale) });
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // Every change asks for a quick frame now and a settled one once things stay still.
  useEffect(() => {
    if (!shown) return;
    queue.request({ params: previewParams(material, view, size.width, size.height, true) });
    const settle = setTimeout(
      () => queue.request({ params: previewParams(material, view, size.width, size.height, false) }),
      SETTLE_MS,
    );
    return () => clearTimeout(settle);
  }, [queue, material, view, size, shown]);

  const choose = (key: "shape" | "lighting" | "background", value: string) => {
    if (key === "shape") onView({ ...view, shape: value as PreviewShape });
    if (key === "lighting") onView({ ...view, lighting: value as PreviewLighting });
    if (key === "background") onView({ ...view, background: value as PreviewBackground });
  };

  return (
    <div className="cn-mat-preview">
      <div
        ref={box}
        className="cn-mat-stage"
        aria-label="Material preview"
        role="img"
        onPointerDown={(e) => {
          drag.current = { x: e.clientX, y: e.clientY };
          e.currentTarget.setPointerCapture(e.pointerId);
        }}
        onPointerMove={(e) => {
          const from = drag.current;
          if (from === undefined) return;
          drag.current = { x: e.clientX, y: e.clientY };
          onView(orbit(view, e.clientX - from.x, e.clientY - from.y));
        }}
        onPointerUp={() => (drag.current = undefined)}
        onWheel={(e) => onView(zoom(view, e.deltaY))}
      >
        {src !== undefined && <img src={src} alt="" draggable={false} />}
        {error !== undefined && (
          <p role="alert" className="cn-mat-preview-error">
            {error}
          </p>
        )}
      </div>
      {!compact && (
        <div className="cn-mat-preview-bar">
          {CHOICES.map((choice) => (
            <div key={choice.key} role="radiogroup" aria-label={choice.label} className="cn-mat-segment">
              {choice.options.map(([value, text]) => (
                <button
                  key={value}
                  role="radio"
                  aria-checked={view[choice.key] === value}
                  onClick={() => choose(choice.key, value)}
                >
                  {text}
                </button>
              ))}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
