// The Sequence editor's timeline (M20 20.6–20.7): the scrub bar with frame ticks, the red playhead,
// the Notifies group (one lane per notify track) and the Curves group (a dope-sheet row of key
// diamonds per control channel, or one channel in the curve editor) and the Tracks group (20.8: the
// same for bone layer channels). Right-click a track for Add Notify…, Add / Insert / Remove Notify
// Track; a notify for its begin time, frame, copy, paste, delete and replace; the Curves header for
// Add Curve…; the Tracks header for Apply / Remove Layers; a row for Edit Curve and Remove.
// Ctrl+wheel zooms, wheel pans. Every change is one `anim.clip_apply` (one undo step).
import { useEffect, useMemo, useRef, useState } from "react";

import type { EditorSession } from "../../engine/session";
import { Icon } from "../../icons/Icon";
import { type Menu, MenuList, useDismiss } from "../../ui/Menu";
import "../../ui/styles";
import type { ClipInfo } from "../clip";
import type { Playback } from "../playback";
import {
  beginTime,
  type ClipEdit,
  dragTarget,
  type EventRow,
  FLASH_SECONDS,
  fitScale,
  frameAt,
  frameToPx,
  justFired,
  lanes,
  moveEdits,
  nextTrackName,
  panBy,
  pxToFrame,
  rulerTicks,
  snapFrame,
  type TimeScale,
  zoomAround,
} from "./model";
import { AddCurve, type RigChannel } from "./AddCurve";
import { CurveEditor } from "./CurveEditor";
import { KeyLanes } from "./KeyLanes";
import {
  deleteKeyEdits,
  type Key,
  type KeyGroup,
  type KeyId,
  type KeyRow,
  keyRows,
  moveKeyEdits,
  setKeyEdits,
  shapeEdits,
} from "./keys";
import { LANE_HEIGHT, NotifyTrack } from "./NotifyTrack";
import { parseName, parseNumber, Prompt, type PromptSpec } from "./Prompt";

/** The track-name column's width in px. */
const HEADS = 150;
const NOT_YET = "Not yet";

export interface NotifyRef {
  name: string;
  index: number;
}

/** A key group's names: its header, its rows, and what its header menu is called. */
const GROUP = {
  curves: { title: "Curves", row: "Curve" },
  layers: { title: "Tracks", row: "Track" },
} as const;

/** The bone of a layer channel (`<bone>.<part>.<axis>`; bone names may contain dots). */
export const layerBone = (channel: string): string => channel.split(".").slice(0, -2).join(".");

function menuLabel(menu: MenuAt): string {
  switch (menu.kind) {
    case "notify":
      return "Notify";
    case "track":
      return "Notify track";
    case "group":
      return GROUP[menu.on].title;
    case "row":
      return GROUP[menu.on].row;
    case "key":
      return "Keys";
  }
}

const NONE: ReadonlySet<KeyId> = new Set();

/** The curve editor's smallest height in px (it fills what the timeline leaves it). */
const MIN_CURVE_HEIGHT = 80;
/** The ruler and the group rows the curve editor shares the timeline with. */
const CHROME_HEIGHT = 20 + 3 * 22;

interface Props {
  session: EditorSession;
  info: ClipInfo;
  /** The clip's rig's animatable channels (Add Curve…). */
  rigChannels: readonly RigChannel[];
  /** The control channel shown in Details. */
  channel?: string | undefined;
  onChannel: (channel: string | undefined) => void;
  /** The selected bone (its layer rows show selected). */
  bone?: string | undefined;
  /** A layer row picks its bone. */
  onBone?: ((bone: string) => void) | undefined;
  playback: Playback;
  onSeek: (frame: number) => void;
  /** Applies edits as one step. */
  onEdit: (edits: ClipEdit[]) => void;
  selected?: NotifyRef | undefined;
  onSelect: (notify: NotifyRef | undefined) => void;
}

type MenuAt =
  | { kind: "notify"; row: EventRow; x: number; y: number }
  | { kind: "track"; track: string; frame: number; x: number; y: number }
  | { kind: "group"; on: KeyGroup; x: number; y: number }
  | { kind: "row"; on: KeyGroup; channel: string; x: number; y: number }
  | { kind: "key"; x: number; y: number };

export function Timeline(props: Props) {
  const { session, info, rigChannels, channel, onChannel, bone, onBone, playback, onSeek, onEdit, selected, onSelect } =
    props;
  const area = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(600);
  const [height, setHeight] = useState(220);
  const [zoomed, setZoomed] = useState<TimeScale>();
  const [open, setOpen] = useState(true);
  const [shut, setShut] = useState<ReadonlySet<KeyGroup>>(new Set());
  const [picked, setPicked] = useState<{ on: KeyGroup; keys: Set<KeyId> }>({ on: "curves", keys: new Set() });
  const [editing, setEditing] = useState<{ on: KeyGroup; channel: string }>();
  const [adding, setAdding] = useState(false);
  const [menu, setMenu] = useState<MenuAt>();
  const [prompt, setPrompt] = useState<PromptSpec<never>>();
  const [clipboard, setClipboard] = useState<string>();
  const menuRoot = useRef<HTMLDivElement>(null);
  useDismiss(menuRoot, menu !== undefined, () => setMenu(undefined));
  const scale = zoomed ?? fitScale(info.frames, width);
  const whole = info.kind === "text";
  const tracks = useMemo(() => (info.tracks.length > 0 ? info.tracks : ["1"]), [info.tracks]);
  const rows = useMemo(() => lanes(tracks, info.events), [tracks, info.events]);
  const curves = info.curves as Record<string, Key[]>;
  const layers = useMemo(() => (info.layers ?? {}) as Record<string, Key[]>, [info.layers]);
  const channelsOf = (on: KeyGroup) => (on === "curves" ? curves : layers);
  const curveRows = useMemo(() => keyRows(curves), [curves]);
  const layerRows = useMemo(() => keyRows(layers), [layers]);
  const rowsOf = (on: KeyGroup) => (on === "curves" ? curveRows : layerRows);
  const editable = !info.read_only;
  const keys = picked.keys;
  const pick = (on: KeyGroup) => (next: Set<KeyId>) => setPicked({ on, keys: next });
  const isOpen = (on: KeyGroup) => !shut.has(on);
  const toggle = (on: KeyGroup) =>
    setShut((s) => {
      const next = new Set(s);
      if (!next.delete(on)) next.add(on);
      return next;
    });
  const curveHeight = Math.max(MIN_CURVE_HEIGHT, height - CHROME_HEIGHT - (open ? tracks.length * LANE_HEIGHT : 0) - 2);

  useEffect(() => {
    const el = area.current;
    if (el === null || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      setWidth(el.clientWidth || 600);
      setHeight(el.parentElement?.clientHeight || 220);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const ask = <T,>(spec: PromptSpec<T>) => setPrompt(spec as unknown as PromptSpec<never>);
  const at = (frame: number) => snapFrame(frame, info.frames, whole);
  const window = FLASH_SECONDS * info.rate * Math.max(Math.abs(playback.speed), 1);
  const fired = (row: EventRow) =>
    playback.playing && justFired(row.frame, playback.frame, window, info.frames, playback.loop);

  const addNotify = (track: string, frame: number) =>
    ask({
      title: "Add Notify",
      label: "Notify name",
      initial: "",
      parse: parseName,
      apply: (name: string) => onEdit([{ AddEvent: { name, frame: at(frame), track } }]),
    });

  const notifyMenu = (row: EventRow): Menu["items"] => [
    {
      label: "Notify Begin Time…",
      run: () =>
        ask({
          title: "Notify Begin Time",
          label: "Seconds",
          initial: String(Number(beginTime(row.frame, info.rate).toFixed(4))),
          parse: parseNumber(0, info.frames / info.rate, false),
          apply: (s: number) =>
            onEdit(moveEdits(row, { frame: frameAt(s, info.rate, info.frames, whole), track: row.track })),
        }),
    },
    {
      label: "Notify Frame…",
      run: () =>
        ask({
          title: "Notify Frame",
          label: "Frame",
          initial: String(Number(row.frame.toFixed(3))),
          parse: parseNumber(0, info.frames, whole),
          apply: (f: number) => onEdit(moveEdits(row, { frame: f, track: row.track })),
        }),
    },
    "separator",
    { label: "Copy", shortcut: "⌘C", run: () => setClipboard(row.name) },
    pasteItem(row.track),
    { label: "Delete", shortcut: "Del", run: () => remove(row) },
    "separator",
    {
      label: "Replace with Notify…",
      run: () =>
        ask({
          title: "Replace with Notify",
          label: "Notify name",
          initial: row.name,
          parse: parseName,
          apply: (to: string) => onEdit([{ RenameEvent: { name: row.name, index: row.index, to } }]),
        }),
    },
  ];

  const pasteItem = (track: string) => ({
    label: "Paste",
    shortcut: "⌘V",
    enabled: clipboard !== undefined,
    hint: clipboard === undefined ? "Copy a notify first" : `Paste ${clipboard} at the playhead`,
    run: () => clipboard !== undefined && onEdit([{ AddEvent: { name: clipboard, frame: at(playback.frame), track } }]),
  });

  const trackMenu = (track: string, frame: number): Menu["items"] => {
    const index = tracks.indexOf(track);
    return [
      { label: "Add Notify…", run: () => addNotify(track, frame) },
      { label: "Add Notify State…", enabled: false, hint: NOT_YET, run: () => undefined },
      pasteItem(track),
      "separator",
      { label: "Add Notify Track", run: () => onEdit([{ AddTrack: { name: nextTrackName(tracks) } }]) },
      {
        label: "Insert Notify Track",
        run: () => onEdit([{ AddTrack: { name: nextTrackName(tracks), at: Math.max(index, 0) } }]),
      },
      {
        label: "Remove Notify Track",
        enabled: tracks.length > 1,
        hint: tracks.length > 1 ? "Removes the track and its notifies" : "A clip keeps one notify track",
        run: () => onEdit([{ RemoveTrack: { name: track } }]),
      },
      {
        label: "Rename Notify Track…",
        run: () =>
          ask({
            title: "Rename Notify Track",
            label: "Track name",
            initial: track,
            parse: parseName,
            apply: (to: string) => to !== track && onEdit([{ RenameTrack: { name: track, to } }]),
          }),
      },
    ];
  };

  const layered = Object.keys(layers).length > 0;
  const groupMenu = (on: KeyGroup): Menu["items"] =>
    on === "curves"
      ? [
          {
            label: "Add Curve…",
            enabled: editable,
            hint: editable ? "Key a control of the clip's rig" : "Create an editable copy to add curves",
            run: () => setAdding(true),
          },
        ]
      : [
          {
            label: "Apply Layers",
            enabled: editable && layered,
            hint: layered ? "Bake every layer into its bone's motion" : "Key a bone in Details to add a layer",
            run: () => {
              setEditing(undefined);
              onEdit([{ ApplyLayers: {} }]);
            },
          },
          {
            label: "Remove Layers",
            enabled: editable && layered,
            hint: "Drop every layer; the motion is as it was",
            run: () => {
              setEditing(undefined);
              onEdit([{ RemoveLayers: {} }]);
            },
          },
        ];
  const rowMenu = (on: KeyGroup, name: string): Menu["items"] => [
    { label: "Edit Curve", run: () => setEditing({ on, channel: name }) },
    ...(on === "layers"
      ? [
          {
            label: `Apply Layers to ${layerBone(name)}`,
            enabled: editable,
            run: () => onEdit([{ ApplyLayers: { bones: [layerBone(name)] } }]),
          },
        ]
      : []),
    {
      label: `Remove ${GROUP[on].row}`,
      enabled: editable,
      run: () => {
        if (editing?.channel === name) setEditing(undefined);
        onEdit([{ DeleteKeys: { on, channel: name, frames: (channelsOf(on)[name] ?? []).map((k) => k.frame) } }]);
      },
    },
  ];
  const keyMenu = (): Menu["items"] => {
    const on = picked.on;
    return [
      { label: "Constant", run: () => onEdit(shapeEdits(on, keys, { interp: "Constant" })) },
      { label: "Linear", run: () => onEdit(shapeEdits(on, keys, { interp: "Linear" })) },
      { label: "Cubic (smooth)", run: () => onEdit(shapeEdits(on, keys, { interp: "Cubic" })) },
      "separator",
      { label: "Auto Tangent", run: () => onEdit(shapeEdits(on, keys, { tangent: "Auto" })) },
      { label: "Flat Tangent", run: () => onEdit(shapeEdits(on, keys, { tangent: "Flat" })) },
      "separator",
      { label: "Delete", shortcut: "Del", run: () => deleteKeys() },
    ];
  };
  const deleteKeys = () => {
    onEdit(deleteKeyEdits(picked.on, keys));
    setPicked({ on: picked.on, keys: new Set() });
  };
  /** Keys the edited channel at the playhead with its current value. */
  const keyAtPlayhead = ({ on, channel: name }: { on: KeyGroup; channel: string }) => {
    const frame = at(playback.frame);
    const keyed = channelsOf(on)[name] ?? [];
    void session
      .call<{ values: number[] }>("anim.curve_sample", { keys: keyed, frames: [frame] })
      .then((r) => onEdit(setKeyEdits(on, name, [{ frame, value: r.values[0] ?? 0 }])));
  };
  const rowSelected = (on: KeyGroup, r: KeyRow) =>
    on === "curves" ? r.channel === channel : bone !== undefined && layerBone(r.channel) === bone;
  const choose = (on: KeyGroup, r: KeyRow) => {
    if (on === "layers") onBone?.(layerBone(r.channel));
    else onChannel(r.channel === channel ? undefined : r.channel);
  };
  /** A group's rows show unless the other group's curve is in the editor. */
  const rowsShown = (on: KeyGroup) => isOpen(on) && (editing === undefined || editing.on === on);

  const groupHeads = (on: KeyGroup) => (
    <div key={on} style={{ display: "contents" }}>
      <div
        className="cn-anim-group cn-tl-group-row"
        onContextMenu={(e) => {
          e.preventDefault();
          setMenu({ kind: "group", on, x: e.clientX, y: e.clientY });
        }}
      >
        <button type="button" aria-expanded={isOpen(on)} onClick={() => toggle(on)}>
          <Icon name={isOpen(on) ? "caretDown" : "caretRight"} size={10} /> {GROUP[on].title}
        </button>
        <button
          type="button"
          className="cn-iconbtn"
          aria-label={`${GROUP[on].title} menu`}
          onClick={(e) => setMenu({ kind: "group", on, x: e.clientX, y: e.clientY })}
        >
          <Icon name={on === "curves" ? "add" : "caretDown"} size={10} />
        </button>
      </div>
      {rowsShown(on) && editing !== undefined && (
        <div className="cn-tl-track-head cn-tl-editing" style={{ height: curveHeight }}>
          <span title={editing.channel}>{editing.channel}</span>
          <button type="button" onClick={() => setEditing(undefined)}>
            Dope Sheet
          </button>
        </div>
      )}
      {rowsShown(on) &&
        editing === undefined &&
        rowsOf(on).map((r) => (
          <div
            key={r.channel}
            className="cn-tl-track-head"
            data-selected={rowSelected(on, r)}
            style={{ height: LANE_HEIGHT }}
            onClick={() => choose(on, r)}
            onContextMenu={(e) => {
              e.preventDefault();
              setMenu({ kind: "row", on, channel: r.channel, x: e.clientX, y: e.clientY });
            }}
          >
            <span title={r.channel}>{r.channel}</span>
            <button
              type="button"
              className="cn-iconbtn"
              aria-label={`${GROUP[on].row} ${r.channel} menu`}
              onClick={(e) => {
                e.stopPropagation();
                setMenu({ kind: "row", on, channel: r.channel, x: e.clientX, y: e.clientY });
              }}
            >
              <Icon name="caretDown" size={10} />
            </button>
          </div>
        ))}
    </div>
  );

  const groupArea = (on: KeyGroup) => {
    const editedKeys = editing?.on === on ? channelsOf(on)[editing.channel] : undefined;
    return (
      <div key={on} style={{ display: "contents" }}>
        <div className="cn-tl-band" />
        {rowsShown(on) && editing !== undefined && editedKeys !== undefined && (
          <CurveEditor
            session={session}
            on={on}
            channel={editing.channel}
            keys={editedKeys}
            scale={scale}
            width={width}
            height={curveHeight}
            frames={info.frames}
            playhead={playback.frame}
            readOnly={!editable}
            selection={picked.on === on ? keys : NONE}
            onSelection={pick(on)}
            onEdit={onEdit}
          />
        )}
        {rowsShown(on) && editing === undefined && (
          <KeyLanes
            label={`${GROUP[on].row} keys`}
            rows={rowsOf(on)}
            scale={scale}
            width={width}
            frames={info.frames}
            selection={picked.on === on ? keys : NONE}
            onSelection={pick(on)}
            onMove={editable ? (by) => onEdit(moveKeyEdits(on, keys, by)) : undefined}
            onKeyMenu={editable ? (_, x, y) => setMenu({ kind: "key", x, y }) : undefined}
          />
        )}
      </div>
    );
  };

  const remove = (row: EventRow) => {
    onSelect(undefined);
    onEdit([{ RemoveEvent: { name: row.name, index: row.index } }]);
  };
  const selectedRow = info.events.find(
    (e) => selected !== undefined && e.name === selected.name && e.index === selected.index,
  );

  const scrub = (e: React.PointerEvent<HTMLDivElement>) => {
    const left = e.currentTarget.getBoundingClientRect().left;
    onSeek(snapFrame(pxToFrame(scale, e.clientX - left), info.frames, !playback.playing));
  };
  const head = frameToPx(scale, playback.frame);

  return (
    <div
      className="cn-tl"
      tabIndex={0}
      aria-label="Timeline editor"
      onKeyDown={(e) => {
        if ((e.key === "Delete" || e.key === "Backspace") && keys.size > 0 && editable) {
          e.preventDefault();
          deleteKeys();
        } else if (e.key === "Enter" && editing !== undefined && editable) {
          e.preventDefault();
          keyAtPlayhead(editing);
        } else if ((e.key === "Delete" || e.key === "Backspace") && selectedRow !== undefined) {
          e.preventDefault();
          remove(selectedRow);
        } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "c" && selectedRow !== undefined) {
          setClipboard(selectedRow.name);
        } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "v" && clipboard !== undefined) {
          const track = selectedRow?.track ?? tracks[0] ?? "1";
          onEdit([{ AddEvent: { name: clipboard, frame: at(playback.frame), track } }]);
        }
      }}
    >
      <div className="cn-tl-heads" style={{ width: HEADS }}>
        <div className="cn-tl-ruler-head" />
        <button
          type="button"
          className="cn-anim-group"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
          onContextMenu={(e) => {
            e.preventDefault();
            setMenu({
              kind: "track",
              track: tracks[tracks.length - 1] ?? "1",
              frame: playback.frame,
              x: e.clientX,
              y: e.clientY,
            });
          }}
        >
          <Icon name={open ? "caretDown" : "caretRight"} size={10} /> Notifies
        </button>
        {open &&
          tracks.map((t) => (
            <div
              key={t}
              className="cn-tl-track-head"
              style={{ height: LANE_HEIGHT }}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu({ kind: "track", track: t, frame: playback.frame, x: e.clientX, y: e.clientY });
              }}
            >
              <span>{t}</span>
              <button
                type="button"
                className="cn-iconbtn"
                aria-label={`Track ${t} menu`}
                onClick={(e) => setMenu({ kind: "track", track: t, frame: playback.frame, x: e.clientX, y: e.clientY })}
              >
                <Icon name="caretDown" size={10} />
              </button>
            </div>
          ))}
        {groupHeads("curves")}
        {groupHeads("layers")}
      </div>
      <div
        ref={area}
        className="cn-tl-area"
        onWheel={(e) => {
          const left = e.currentTarget.getBoundingClientRect().left;
          if (e.ctrlKey || e.metaKey) setZoomed(zoomAround(scale, e.deltaY < 0 ? 1.2 : 1 / 1.2, e.clientX - left));
          else if (e.deltaX !== 0 || e.shiftKey) setZoomed(panBy(scale, e.deltaX || e.deltaY));
        }}
      >
        <div
          role="slider"
          aria-label="Scrub"
          aria-valuemin={0}
          aria-valuemax={info.frames}
          aria-valuenow={Number(playback.frame.toFixed(2))}
          className="cn-tl-ruler"
          onPointerDown={(e) => {
            e.currentTarget.setPointerCapture?.(e.pointerId);
            scrub(e);
          }}
          onPointerMove={(e) => e.buttons === 1 && scrub(e)}
          onDoubleClick={() => setZoomed(undefined)}
          title="Drag to scrub · Ctrl+wheel zooms · double-click fits"
        >
          {rulerTicks(scale, width, info.frames).map((f) => (
            <span key={f} className="cn-tl-tick" style={{ left: frameToPx(scale, f) }}>
              {f}
            </span>
          ))}
          <span className="cn-tl-end" style={{ left: frameToPx(scale, info.frames) }} />
        </div>
        <div className="cn-tl-band" />
        {open &&
          rows.map((lane) => (
            <NotifyTrack
              key={lane.track}
              track={lane.track}
              notifies={lane.notifies}
              scale={scale}
              width={width}
              selected={selected}
              fired={fired}
              onSelect={(row) => onSelect({ name: row.name, index: row.index })}
              onDrop={(row, dx, dLanes) => {
                const edits = moveEdits(row, dragTarget(row, dx, dLanes, scale, tracks, info.frames, whole));
                if (edits.length > 0) onEdit(edits);
              }}
              onNotifyMenu={(row, x, y) => setMenu({ kind: "notify", row, x, y })}
              onLaneMenu={(px, x, y) =>
                setMenu({ kind: "track", track: lane.track, frame: pxToFrame(scale, px), x, y })
              }
            />
          ))}
        {groupArea("curves")}
        {groupArea("layers")}
        <div className="cn-tl-band" />
        <div className="cn-tl-playhead" aria-hidden style={{ left: head }} />
      </div>
      {menu !== undefined && (
        <div ref={menuRoot}>
          <MenuList
            label={menuLabel(menu)}
            items={
              menu.kind === "notify"
                ? notifyMenu(menu.row)
                : menu.kind === "track"
                  ? trackMenu(menu.track, menu.frame)
                  : menu.kind === "group"
                    ? groupMenu(menu.on)
                    : menu.kind === "row"
                      ? rowMenu(menu.on, menu.channel)
                      : keyMenu()
            }
            style={{ position: "fixed", left: menu.x, top: menu.y }}
            onDone={() => setMenu(undefined)}
          />
        </div>
      )}
      {prompt !== undefined && <Prompt spec={prompt} onClose={() => setPrompt(undefined)} />}
      {adding && (
        <AddCurve
          channels={rigChannels}
          keyed={new Set(Object.keys(curves))}
          onClose={() => setAdding(false)}
          onPick={(c) => {
            onEdit(setKeyEdits("curves", c.channel, [{ frame: at(playback.frame), value: c.value }]));
            onChannel(c.channel);
          }}
        />
      )}
    </div>
  );
}
