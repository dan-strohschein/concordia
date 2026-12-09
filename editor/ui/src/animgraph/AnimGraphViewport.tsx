// The Animation Blueprint's viewport (M20 20.12–20.14, ADR-0422): `animgraph.preview` of the graph
// on its character, played live. While playing, each animation frame asks for a picture and the
// frame queue sends one when the last is back (one in flight), measuring the seconds it advances
// as it is sent; paused, it draws on change (a quick frame, then a settled one). Drag to orbit,
// scroll to zoom. A graph that doesn't compile shows why instead of a picture.
import { useEffect, useMemo, useRef, useState } from "react";

import type { MethodAnimgraphPreviewResult } from "../api/generated/MethodAnimgraphPreviewResult";
import { type AnimView, orbit, type SceneSettings, zoom } from "../anim/clip";
import { SETTLE_MS } from "../anim/AnimViewport";
import type { EditorSession } from "../engine/session";
import { FrameQueue } from "../viewport/frameQueue";
import type { LivePlayer } from "./livePreview";

export type PreviewResult = MethodAnimgraphPreviewResult;

interface Props {
  session: EditorSession;
  path: string;
  /** The graph compiles: there is something to play. */
  playable: boolean;
  /** Why it doesn't, shown instead of the picture. */
  reason?: string | undefined;
  view: AnimView;
  onView: (view: AnimView) => void;
  scene: SceneSettings;
  /** Whether the tab shows (a hidden tab asks for nothing). */
  shown: boolean;
  /** Bumped when the graph's file changes, to draw it again. */
  revision: number;
  /** The model to draw (default: the model of the graph's first imported clip). */
  mesh?: string | undefined;
  /** Each preview's result (its report). */
  onPreview?: (result: PreviewResult) => void;
  /** Time, triggers and restarts between calls. */
  player: LivePlayer;
  /** The variables' values (`floats`, `ints`, `bools`). */
  inputs: Record<string, unknown>;
  playing: boolean;
  /** Playback speed (1: real time). */
  speed: number;
  /** Bumped to draw now while paused (a trigger fired, Restart). */
  nudge?: number;
}

/** `animgraph.preview` params for the graph's first pose (sizes held to 16..=1024). */
export function previewParams(
  path: string,
  view: AnimView,
  scene: SceneSettings,
  width: number,
  height: number,
  quick: boolean,
  mesh?: string,
): Record<string, unknown> {
  const size = (n: number) => Math.min(Math.max(Math.round(n), 16), 1024);
  return {
    path,
    yaw: view.yaw,
    pitch: view.pitch,
    ...(view.distance === undefined ? {} : { distance: view.distance }),
    ...(mesh === undefined ? {} : { mesh }),
    width: size(width),
    height: size(height),
    frames: quick ? 1 : 4,
    lighting: scene.lighting,
    background: scene.background,
    floor: scene.floor,
    overlays: { bones: scene.bones },
  };
}

export function AnimGraphViewport(props: Props) {
  const { session, path, playable, reason, view, onView, scene, shown, revision, mesh, onPreview } = props;
  const { player, inputs, playing, speed, nudge = 0 } = props;
  const box = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number } | undefined>(undefined);
  const [size, setSize] = useState({ width: 512, height: 512 });
  const [src, setSrc] = useState<string>();
  const [error, setError] = useState<string>();
  const [last, setLast] = useState<PreviewResult>();
  // A job builds its params as it is sent, so the time it advances is measured then.
  const queue = useMemo(
    () =>
      new FrameQueue<() => Record<string, unknown>>((build) =>
        session.call<PreviewResult>("animgraph.preview", build()).then(
          (r) => {
            if (r.image != null) setSrc(`data:${r.image.mime_type};base64,${r.image.data_base64}`);
            setError(undefined);
            setLast(r);
          },
          (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
        ),
      ),
    [session],
  );

  useEffect(() => {
    if (last !== undefined) onPreview?.(last);
  }, [last, onPreview]);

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
    if (!shown || !playable) return;
    const ask = (quick: boolean) =>
      queue.request(() => ({
        ...previewParams(path, view, scene, size.width, size.height, quick, mesh),
        ...inputs,
        ...player.take(playing, speed),
      }));
    if (playing) {
      let frame = 0;
      const tick = () => {
        ask(true);
        frame = requestAnimationFrame(tick);
      };
      tick();
      return () => cancelAnimationFrame(frame);
    }
    ask(true);
    const settle = setTimeout(() => ask(false), SETTLE_MS);
    return () => clearTimeout(settle);
  }, [queue, path, playable, view, scene, size, shown, revision, mesh, inputs, player, playing, speed, nudge]);

  return (
    <div
      ref={box}
      className="cn-anim-stage"
      role="img"
      aria-label="Animation Blueprint viewport"
      onPointerDown={(e) => {
        drag.current = { x: e.clientX, y: e.clientY };
        e.currentTarget.setPointerCapture?.(e.pointerId);
      }}
      onPointerMove={(e) => {
        const from = drag.current;
        if (from === undefined) return;
        drag.current = { x: e.clientX, y: e.clientY };
        onView(orbit(view, e.clientX - from.x, e.clientY - from.y));
      }}
      onPointerUp={() => {
        drag.current = undefined;
      }}
      onWheel={(e) => onView(zoom(view, e.deltaY))}
    >
      {playable && src !== undefined && <img src={src} alt="" draggable={false} />}
      {!playable && (
        <p role="status" className="cn-anim-error">
          {reason ?? "Compile the graph to preview it."}
        </p>
      )}
      {playable && error !== undefined && (
        <p role="alert" className="cn-anim-error">
          {error}
        </p>
      )}
    </div>
  );
}
