// The viewport: Godot's tool strip, View menu and navigation (middle-drag orbit, Shift+middle-drag
// pan, wheel zoom; Alt+left-drag emulates the middle button), click-to-select through
// `viewport.pick`, the Move/Rotate/Scale gizmos, debug view modes, the engine's debug layers and a render stats readout. In a browser
// the picture is a streamed `capture.screenshot` from the editor's own view (ADR-0043 approach D). A pointer tool (the garment
// brush) takes the left button while a panel provides one. While the game plays, a click in the picture
// also gives it the keyboard (`useGameKeys`).
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { type Preset, type Vec3, type View } from "./camera";
import { FILE_DRAG_TYPE } from "../files/FileSystem";
import { placeAsset } from "../files/place";
import type { ProjectFile } from "../files/tree";
import { isTyping } from "../ui/typing";
import { useFly } from "./useFly";
import { useGameKeys } from "./useGameKeys";
import { FrameQueue } from "./frameQueue";
import { GizmoDrag } from "./gizmoDrag";
import { inputTags } from "./latency";
import { isNative, onNativeView, pageGrabsGizmo, reportSlot, setSlotVisible, slotSize } from "./native";
import { type NavParams, useNavigate } from "./navigate";
import { DEFAULT_NAV, type NavSettings, pinchZoom, scaledDrag, wheelMove } from "./navSettings";
import type { Pointer, PointerTool } from "./pointer";
import { gizmoMode, toolForKey, type Tool, type ViewModeId } from "./tools";
import { ViewMenu } from "./ViewMenu";
import { ViewportHud } from "./ViewportHud";
import { Icon } from "../icons/Icon";
import { Button } from "../ui/Button";
import "./viewport.css";

/**
 * The streamed picture's own temporal history ("EDIT" in ASCII): each capture renders one frame on
 * the last, like the native view, instead of settling a fresh jitter cycle per picture.
 */
export const EDITOR_VIEW_HISTORY = 0x45444954;

/** The tool group's buttons, in order, with their shortcut keys. */
const TOOL_BUTTONS = [
  { id: "select", label: "Select", key: "Q" },
  { id: "move", label: "Move", key: "W" },
  { id: "rotate", label: "Rotate", key: "E" },
  { id: "scale", label: "Scale", key: "R" },
] as const satisfies readonly { id: Tool; label: string; key: string }[];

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
  /** The user's navigation settings (ADR-0383). */
  nav?: NavSettings;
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
                history: EDITOR_VIEW_HISTORY,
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
  nav = DEFAULT_NAV,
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
  // Fly mode (ADR-0383): while the right button is held, held flight keys move the camera.
  const fly = useFly(navigate, nav.flySpeed);
  const flying = fly.active;
  const gameKeys = useGameKeys({ session, slot, playing: world === "play" && active, flying });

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
      if (isTyping(e)) return;
      // While flying, W/A/S/D/Q/E steer the camera instead of picking tools (ADR-0383).
      if (flying.current) return;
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
  }, [focusSelection, navigate, flying]);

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
    if (button === 0) gameKeys.take();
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
    if (button === 2) fly.start();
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
    if (d.button === 2) {
      navigate({ look: scaledDrag([dx, dy], nav.orbitSensitivity) });
      [d.x, d.y] = [e.clientX, e.clientY];
      return;
    }
    if (d.button !== 1) return;
    navigate(
      d.shift
        ? { pan: scaledDrag([dx, dy], nav.panSensitivity), height: size.height }
        : { orbit: scaledDrag([dx, dy], nav.orbitSensitivity) },
    );
    [d.x, d.y] = [e.clientX, e.clientY];
  };
  const release = (d: Drag | undefined) => {
    if (d?.button === 2) fly.stop();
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
  // Wheel, trackpad swipe and pinch (ADR-0383). Native listeners: React's wheel listener is passive,
  // and a browser pinch (Ctrl + wheel) or WebKit gesture would otherwise zoom the whole page.
  const gesture = useRef({ nav, navigate, height: size.height });
  useEffect(() => {
    gesture.current = { nav, navigate, height: size.height };
  });
  useEffect(() => {
    const el = slot.current;
    if (el === null) return;
    let scale = 1;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const { nav, navigate, height } = gesture.current;
      const move = wheelMove(e, nav);
      if (move !== undefined) navigate(move.pan ? { pan: move.pan, height } : move);
    };
    const onGestureStart = (e: Event) => {
      e.preventDefault();
      scale = 1;
    };
    const onGestureChange = (e: Event) => {
      e.preventDefault();
      const next = (e as Event & { scale?: number }).scale;
      if (typeof next !== "number") return;
      const zoom = pinchZoom(next / scale, gesture.current.nav);
      scale = next;
      if (zoom !== undefined) gesture.current.navigate({ zoom });
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("gesturestart", onGestureStart);
    el.addEventListener("gesturechange", onGestureChange);
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("gesturestart", onGestureStart);
      el.removeEventListener("gesturechange", onGestureChange);
    };
  }, []);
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
      <div role="toolbar" aria-label="Viewport tools" className="cn-vp-toolbar">
        <div role="group" aria-label="Tools" className="cn-segment">
          {TOOL_BUTTONS.map(({ id, label, key }) => (
            <Button key={id} aria-pressed={tool === id} title={`${label} (${key})`} onClick={() => setTool(id)}>
              <Icon name={id} size={14} />
              {label}
            </Button>
          ))}
        </div>
        <span style={{ flex: 1 }} />
        <ViewMenu
          state={{ grid, ortho: view !== undefined && "Orthographic" in view.projection, viewMode, available, debug }}
          onChoose={onViewMenu}
        />
      </div>
      <div
        ref={slot}
        id="viewport-slot"
        data-testid="viewport"
        className="cn-vp-slot"
        data-native={isNative()}
        onMouseDown={onMouseDown}
        onMouseMove={onMouseMove}
        onMouseUp={onMouseUp}
        onMouseLeave={() => {
          release(drag.current);
          drag.current = undefined;
        }}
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
        {status && <p className="cn-vp-status">{status}</p>}
        <ViewportHud
          session={session}
          world={world}
          ortho={view !== undefined && "Orthographic" in view.projection}
          gameKeys={gameKeys.taken}
        />
      </div>
    </div>
  );
}

/** `list` with `item` added, or removed when it was there. */
function toggled(list: readonly string[], item: string): readonly string[] {
  return list.includes(item) ? list.filter((l) => l !== item) : [...list, item];
}
