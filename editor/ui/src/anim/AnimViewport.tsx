// The Sequence editor's viewport (M20 20.4, ADR-0420): `anim.render` of the clip at the clock's
// frame, streamed like the material preview: one frame in flight, the newest request replacing
// waiting ones (so a slow engine skips frames instead of lagging), quick frames while playing or
// moving and a settled one once still. Drag to orbit, scroll to zoom.
import { useEffect, useMemo, useRef, useState } from "react";

import type { EditorSession } from "../engine/session";
import { FrameQueue } from "../viewport/frameQueue";
import { type AnimView, orbit, renderParams, type RenderResult, type SceneSettings, zoom } from "./clip";
import { imagePoint, pickJoint } from "./skeleton";

interface Props {
  session: EditorSession;
  clip: string;
  frame: number;
  /** The clip moves on its own: keep to quick frames. */
  playing: boolean;
  view: AnimView;
  onView: (view: AnimView) => void;
  /** Whether the tab shows (a hidden tab asks for nothing). */
  shown: boolean;
  /** The bone drawn highlighted. */
  selected?: string | undefined;
  /** Each frame drawn (its joints place the skeleton's picks). */
  onRendered?: (result: RenderResult) => void;
  /** Bumped when the clip's file changes, to redraw the same frame. */
  revision?: number;
  /** The model to draw (default: the clip's). */
  mesh?: string | undefined;
  scene?: SceneSettings | undefined;
  /** Previewed control values (channel → value) over the clip's. */
  controls?: Record<string, number> | undefined;
  /** Previewed bone layer values (channel → value), as if keyed at `frame`. */
  layers?: Record<string, number> | undefined;
  /** A click (not a drag) picked this joint, or nothing. */
  onPick?: (bone: string | undefined) => void;
}

/** A press that moves less than this many pixels is a click (a pick), not an orbit. */
const CLICK_SLOP = 4;

/** After this long without changes, a settled frame replaces the quick ones. */
export const SETTLE_MS = 180;

export function AnimViewport(props: Props) {
  const { session, clip, frame, playing, view, onView, shown, selected, onRendered, revision = 0 } = props;
  const { mesh, scene, controls, layers, onPick } = props;
  const press = useRef<{ x: number; y: number } | undefined>(undefined);
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 512, height: 512 });
  const [src, setSrc] = useState<string>();
  const [error, setError] = useState<string>();
  const drag = useRef<{ x: number; y: number } | undefined>(undefined);
  const [last, setLast] = useState<RenderResult>();
  const queue = useMemo(
    () =>
      new FrameQueue<Record<string, unknown>>((params) =>
        session.call<RenderResult>("anim.render", params).then(
          (r) => {
            setSrc(`data:${r.image.mime_type};base64,${r.image.data_base64}`);
            setError(undefined);
            setLast(r);
          },
          (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
        ),
      ),
    [session],
  );

  useEffect(() => {
    if (last !== undefined) onRendered?.(last);
  }, [last, onRendered]);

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

  useEffect(() => {
    if (!shown) return;
    const ask = (quick: boolean) =>
      queue.request(
        renderParams({
          clip,
          frame,
          view,
          width: size.width,
          height: size.height,
          quick,
          mesh,
          scene,
          controls,
          layers,
          selected,
        }) as Record<string, unknown>,
      );
    ask(true);
    if (playing) return;
    const settle = setTimeout(() => ask(false), SETTLE_MS);
    return () => clearTimeout(settle);
  }, [queue, clip, frame, playing, view, size, shown, selected, revision, mesh, scene, controls, layers]);

  return (
    <div
      ref={box}
      className="cn-anim-stage"
      role="img"
      aria-label="Animation viewport"
      onPointerDown={(e) => {
        drag.current = { x: e.clientX, y: e.clientY };
        press.current = { x: e.clientX, y: e.clientY };
        e.currentTarget.setPointerCapture?.(e.pointerId);
      }}
      onPointerMove={(e) => {
        const from = drag.current;
        if (from === undefined) return;
        drag.current = { x: e.clientX, y: e.clientY };
        onView(orbit(view, e.clientX - from.x, e.clientY - from.y));
      }}
      onPointerUp={(e) => {
        drag.current = undefined;
        const from = press.current;
        press.current = undefined;
        if (from === undefined || last === undefined || onPick === undefined) return;
        if (Math.hypot(e.clientX - from.x, e.clientY - from.y) > CLICK_SLOP) return;
        const at = imagePoint(e.currentTarget.getBoundingClientRect(), last.width, last.height, e.clientX, e.clientY);
        onPick(at === undefined ? undefined : pickJoint(last.joints, at.x, at.y));
      }}
      onWheel={(e) => onView(zoom(view, e.deltaY))}
    >
      {src !== undefined && <img src={src} alt="" draggable={false} />}
      {error !== undefined && (
        <p role="alert" className="cn-anim-error">
          {error}
        </p>
      )}
    </div>
  );
}
