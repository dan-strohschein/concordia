// The viewport: Godot's tool strip, View menu and navigation (middle-drag orbit, Shift+middle-drag
// pan, wheel zoom; Alt+left-drag emulates the middle button), click-to-select through
// `viewport.pick`, the Move/Rotate/Scale gizmos, debug view modes, the engine's debug layers and a render stats readout. In a browser
// the picture is a streamed `capture.screenshot` from the editor's own view (ADR-0043 approach D). A pointer tool (the garment
// brush) takes the left button while a panel provides one.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { type Preset, type Vec3, type View } from "./camera";
import { FILE_DRAG_TYPE } from "../files/FileSystem";
import { placeAsset } from "../files/place";
import type { ProjectFile } from "../files/tree";
import { FrameQueue } from "./frameQueue";
import { GizmoDrag } from "./gizmoDrag";
import { inputTags } from "./latency";
import { isNative, onNativeView, pageGrabsGizmo, reportSlot, setSlotVisible, slotSize } from "./native";
import { type NavParams, useNavigate } from "./navigate";
import type { Pointer, PointerTool } from "./pointer";
import { RenderStatsReadout } from "./RenderStatsReadout";
import { VIEW_MODES, gizmoMode, toolForKey, type Tool, type ViewModeId } from "./tools";

/** A mouse press in the viewport: where, which button, and whether it grabbed the gizmo. */
interface Drag {
  x: number;
  y: number;
  button: number;
  shift: boolean;
  moved: boolean;
  grab: Promise<boolean> | undefined;
  /** The press went to the pointer tool. */
  tool: boolean;
}

interface Capture {
  image: { mime_type: string; data_base64: string };
}

interface Props {
  session: EditorSession;
  world: "edit" | "play";
  selected: string | undefined;
  onSelect: (id: string | undefined) => void;
  /** Draw the ground grid (View menu). */
  grid: boolean;
  onToggleGrid: () => void;
  /** Debug layers panels ask for, drawn with the ones picked in the View menu. */
  layers?: readonly string[];
  /** A tool that takes the left button instead of picking. */
  pointerTool?: PointerTool | undefined;
  /** False while another workspace tab shows (ADR-0381): nothing is drawn and the native view hides. */
  active?: boolean;
}

/** Renders the latest view: streamed `capture.screenshot` in a browser, `viewport.present` into the
 * native view in the shell, through a `FrameQueue`. */
function useStreamedView(session: EditorSession, world: "edit" | "play", viewMode: ViewModeId) {
  const native = isNative();
  const [src, setSrc] = useState<string>();
  const [status, setStatus] = useState<string>();
  const queue = useMemo(
    () =>
      new FrameQueue<Frame>((job) => {
        const dpr = window.devicePixelRatio || 1;
        const call = native
          ? session
              .call("viewport.present", {
                view: job.view,
                width: Math.round(job.width * dpr),
                height: Math.round(job.height * dpr),
                world: job.world,
                ...inputTags.current(),
              })
              .then(() => setStatus(undefined))
          : session
              .call<Capture>("capture.screenshot", {
                view: job.view,
                width: job.width,
                height: job.height,
                world: job.world,
                overlays: true,
                view_mode: job.viewMode,
              })
              .then((c) => {
                setSrc(`data:${c.image.mime_type};base64,${c.image.data_base64}`);
                setStatus(undefined);
              });
        return call.catch((e: unknown) => setStatus(String(e)));
      }),
    [session, native],
  );
  const request = useCallback(
    (view: View, width: number, height: number) => queue.request({ view, width, height, world, viewMode }),
    [queue, world, viewMode],
  );
  return { src, status, request };
}

/** No panel layers: one array, so the overlays effect doesn't re-run every render. */
const NO_LAYERS: readonly string[] = [];

/** One viewport frame to draw. */
interface Frame {
  view: View;
  width: number;
  height: number;
  world: "edit" | "play";
  viewMode: ViewModeId;
}

export function Viewport({
  session,
  world,
  selected,
  onSelect,
  grid,
  onToggleGrid,
  layers = NO_LAYERS,
  pointerTool,
  active = true,
}: Props) {
  const native = isNative();
  const [tool, setTool] = useState<Tool>("select");
  const [viewMode, setViewMode] = useState<ViewModeId>("lit");
  // The engine's debug layers (`viewport.overlays` lists them) and those picked in the View menu.
  const [available, setAvailable] = useState<readonly string[]>([]);
  const [picked, setPicked] = useState<readonly string[]>([]);
  const debug = useMemo(() => [...new Set([...picked, ...layers])], [picked, layers]);
  const [view, setView] = useState<View>();
  const [size, setSize] = useState({ width: 640, height: 360 });
  const slot = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | undefined>(undefined);
  const gizmo = useMemo(() => new GizmoDrag(session, EDITOR_ACTOR), [session]);
  const { src, status, request } = useStreamedView(session, world, viewMode);
  const navigate = useNavigate(session, setView);
  const latest = useRef({ view, size, active });
  useEffect(() => {
    latest.current = { view, size, active };
  }, [view, size, active]);

  useEffect(() => navigate({}), [navigate]);
  useEffect(() => (native ? onNativeView(setView) : undefined), [native]);
  useEffect(() => {
    const element = slot.current;
    if (!element) return;
    const observer = new ResizeObserver(([entry]) => {
      const box = entry?.contentRect;
      // A hidden tab measures 0 × 0; keep the last real size for when it shows again.
      if (box && box.width > 0 && box.height > 0) setSize(slotSize(box));
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  // Redraw on resize, world changes and, in a browser, camera moves. Natively the engine redraws
  // camera moves itself (`viewport.navigate`).
  const redraw = useCallback(() => {
    const { view: v, size: s, active: shown } = latest.current;
    if (v && shown) request(v, s.width, s.height);
  }, [request]);
  const hasView = view !== undefined;
  useEffect(redraw, [redraw, size, hasView, active]);
  useEffect(() => {
    if (!native) redraw();
  }, [native, redraw, view]);
  useEffect(() => session.onEvent(redraw), [session, redraw]);
  // The engine draws the selection and the gizmo (ADR-0047); the page only says what to show.
  const mode = gizmoMode(tool);
  useEffect(() => {
    const overlays = {
      selection: selected === undefined ? [] : [selected],
      gizmo: mode !== undefined && selected !== undefined ? { entity: selected, mode } : null,
      grid,
      scale: window.devicePixelRatio || 1,
      view_mode: viewMode,
      debug,
    };
    void session.call<{ layers?: string[] }>("viewport.overlays", overlays).then((r) => {
      if (Array.isArray(r.layers)) setAvailable(r.layers);
      if (!native) redraw();
    });
  }, [session, selected, mode, grid, viewMode, debug, native, redraw]);
  // In the native shell: keep the Metal view on the slot (while playing, the engine redraws it each tick).
  useEffect(() => {
    if (!native || !slot.current || !active) return;
    void reportSlot(slot.current);
  }, [native, size, active]);
  // While another tab shows, the native view hides and stops taking input (ADR-0381).
  useEffect(() => {
    if (native) void setSlotVisible(active);
  }, [native, active]);

  const focusSelection = useCallback(async () => {
    if (selected === undefined) return;
    const data = await session.entity(selected);
    const t = (data.components["Transform"] as { translation?: Vec3 } | undefined)?.translation;
    if (t) navigate({ focus: t });
  }, [session, selected, navigate]);

  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
      const picked = toolForKey(e);
      if (picked) setTool(picked);
      if (e.key === "f" && !e.metaKey && !e.ctrlKey) void focusSelection();
      const byCode: Record<string, NavParams> = {
        Numpad1: { preset: "front" },
        Numpad3: { preset: "right" },
        Numpad7: { preset: "top" },
        Numpad5: { toggle_ortho: true },
      };
      const move = byCode[e.code];
      if (move) navigate(move);
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  }, [focusSelection, navigate]);

  const pick = (x: number, y: number) => {
    if (!view) return;
    session
      .call<{ entity: string | null }>("viewport.pick", { view, x, y, width: size.width, height: size.height, world })
      .then(
        (hit) => onSelect(hit.entity ?? undefined),
        () => onSelect(undefined),
      );
  };
  const local = (e: React.MouseEvent) => {
    const box = slot.current?.getBoundingClientRect();
    return { x: Math.floor(e.clientX - (box?.left ?? 0)), y: Math.floor(e.clientY - (box?.top ?? 0)) };
  };
  /** Where the pointer is, for the pointer tool (inside the slot only). */
  const pointer = (e: React.MouseEvent): Pointer | undefined => {
    const p = local(e);
    const inside = p.x >= 0 && p.y >= 0 && p.x < size.width && p.y < size.height;
    return view && inside ? { view, ...p, ...size } : undefined;
  };
  const toTool = (send: (p: Pointer) => Promise<void>, e: React.MouseEvent) => {
    const p = pointer(e);
    if (p) void send(p).then(redraw);
  };
  const onMouseDown = (e: React.MouseEvent) => {
    const button = e.altKey && e.button === 0 ? 1 : e.button;
    if (pointerTool && button === 0) {
      drag.current = {
        x: e.clientX,
        y: e.clientY,
        button,
        shift: e.shiftKey,
        moved: true,
        grab: undefined,
        tool: true,
      };
      toTool((p) => pointerTool.down(p), e);
      return;
    }
    // A left press may grab the engine-drawn gizmo, unless the shell's native input does (macOS).
    const grab =
      pageGrabsGizmo() && button === 0 && mode !== undefined && selected !== undefined
        ? gizmo.start(local(e).x, local(e).y, size)
        : undefined;
    drag.current = { x: e.clientX, y: e.clientY, button, shift: e.shiftKey, moved: false, grab, tool: false };
  };
  const onMouseMove = (e: React.MouseEvent) => {
    const d = drag.current;
    if (pointerTool && (d === undefined || d.tool)) toTool((p) => pointerTool.move(p), e);
    if (!d || d.tool) return;
    const [dx, dy] = [e.clientX - d.x, e.clientY - d.y];
    if (Math.abs(dx) + Math.abs(dy) > 3) d.moved = true;
    if (d.grab) gizmo.move(local(e).x, local(e).y, e.timeStamp);
    if (d.button !== 1) return;
    navigate(d.shift ? { pan: [dx, dy], height: size.height } : { orbit: [dx, dy] });
    [d.x, d.y] = [e.clientX, e.clientY];
  };
  const release = (d: Drag | undefined) => {
    if (d?.grab) void d.grab.then(() => gizmo.end());
    if (d?.tool && pointerTool) void pointerTool.up().then(redraw);
  };
  const onMouseUp = (e: React.MouseEvent) => {
    const d = drag.current;
    drag.current = undefined;
    release(d);
    if (d && d.button === 0 && !d.moved) {
      const p = local(e);
      if (p.x >= 0 && p.y >= 0 && p.x < size.width && p.y < size.height) pick(p.x, p.y);
    }
  };
  const onWheel = (e: React.WheelEvent) => navigate({ zoom: Math.sign(e.deltaY) });
  const onViewMenu = (choice: string) => {
    if (choice.startsWith("mode:")) setViewMode(choice.slice(5) as ViewModeId);
    else if (choice.startsWith("layer:")) setPicked((old) => toggled(old, choice.slice(6)));
    else if (choice === "grid") onToggleGrid();
    else if (choice === "ortho") navigate({ toggle_ortho: true });
    else if (choice === "focus") void focusSelection();
    else if (choice !== "") navigate({ preset: choice as Preset });
  };

  return (
    <div style={{ display: "grid", gridTemplateRows: "28px 1fr", height: "100%", minHeight: 0 }}>
      <div
        role="toolbar"
        aria-label="Viewport tools"
        style={{ display: "flex", gap: 4, alignItems: "center", padding: "0 6px", background: "#262626" }}
      >
        <button aria-pressed={tool === "select"} onClick={() => setTool("select")} title="Select (Q)">
          Select
        </button>
        <button aria-pressed={tool === "move"} onClick={() => setTool("move")} title="Move (W)">
          Move
        </button>
        <button aria-pressed={tool === "rotate"} onClick={() => setTool("rotate")} title="Rotate (E)">
          Rotate
        </button>
        <button aria-pressed={tool === "scale"} onClick={() => setTool("scale")} title="Scale (R)">
          Scale
        </button>
        <span style={{ flex: 1 }} />
        <RenderStatsReadout session={session} />
        <select aria-label="View" value="" onChange={(e) => onViewMenu(e.target.value)}>
          <option value="">View ▾</option>
          <option value="grid">Toggle grid</option>
          <option value="ortho">Toggle orthographic (Num 5)</option>
          <option value="front">Front (Num 1)</option>
          <option value="right">Right (Num 3)</option>
          <option value="top">Top (Num 7)</option>
          <option value="iso">Isometric</option>
          <option value="focus">Focus selection (F)</option>
          {available.length > 0 && (
            <optgroup label="Debug layers">
              {available.map((l) => (
                <option key={l} value={`layer:${l}`}>
                  {debug.includes(l) ? "✓ " : ""}
                  {l}
                </option>
              ))}
            </optgroup>
          )}
          <optgroup label="Display">
            {VIEW_MODES.map((m) => (
              <option key={m.id} value={`mode:${m.id}`}>
                {m.id === viewMode ? "✓ " : ""}
                {m.label}
              </option>
            ))}
          </optgroup>
        </select>
      </div>
      <div
        ref={slot}
        id="viewport-slot"
        data-testid="viewport"
        style={{
          position: "relative",
          minHeight: 0,
          background: isNative() ? "transparent" : "#111",
          overflow: "hidden",
          userSelect: "none",
        }}
        onMouseDown={onMouseDown}
        onMouseMove={onMouseMove}
        onMouseUp={onMouseUp}
        onMouseLeave={() => {
          release(drag.current);
          drag.current = undefined;
        }}
        onWheel={onWheel}
        onContextMenu={(e) => e.preventDefault()}
        onDragOver={(e) => {
          if (world !== "edit" || !e.dataTransfer.types.includes(FILE_DRAG_TYPE)) return;
          e.preventDefault();
          e.dataTransfer.dropEffect = "copy";
        }}
        onDrop={(e) => {
          const data = e.dataTransfer.getData(FILE_DRAG_TYPE);
          if (world !== "edit" || data === "" || !view) return;
          e.preventDefault();
          const p = local(e);
          const x = Math.min(Math.max(p.x, 0), size.width - 1);
          const y = Math.min(Math.max(p.y, 0), size.height - 1);
          placeAsset(session, JSON.parse(data) as ProjectFile, { view, x, y, ...size }).then(onSelect, (err: unknown) =>
            console.warn("drop failed", err),
          );
        }}
      >
        {src && (
          <img
            alt="Viewport"
            draggable={false}
            src={src}
            style={{ width: "100%", height: "100%", display: "block", pointerEvents: "none" }}
          />
        )}
        {status && <p style={{ position: "absolute", bottom: 4, left: 8, color: "#f88" }}>{status}</p>}
        <span style={{ position: "absolute", top: 6, left: 8, opacity: 0.7 }}>
          {world === "play" ? "Playing · " : ""}
          {view && "Orthographic" in view.projection ? "Orthographic" : "Perspective"}
        </span>
      </div>
    </div>
  );
}

/** `list` with `item` added, or removed when it was there. */
function toggled(list: readonly string[], item: string): readonly string[] {
  return list.includes(item) ? list.filter((l) => l !== item) : [...list, item];
}
