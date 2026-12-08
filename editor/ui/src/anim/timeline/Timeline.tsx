// The Sequence editor's timeline (M20 20.6): the scrub bar with frame ticks, the red playhead, and
// the Notifies group, one lane per notify track. Right-click a track for Add Notify…, Add / Insert /
// Remove Notify Track; right-click a notify for its begin time, frame, copy, paste, delete and
// replace. Ctrl+wheel zooms, wheel pans. Every change is one `anim.clip_apply` (one undo step).
import { useEffect, useMemo, useRef, useState } from "react";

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
import { LANE_HEIGHT, NotifyTrack } from "./NotifyTrack";
import { parseName, parseNumber, Prompt, type PromptSpec } from "./Prompt";

/** The track-name column's width in px. */
const HEADS = 150;
const NOT_YET = "Not yet";

export interface NotifyRef {
  name: string;
  index: number;
}

interface Props {
  info: ClipInfo;
  playback: Playback;
  onSeek: (frame: number) => void;
  /** Applies edits as one step. */
  onEdit: (edits: ClipEdit[]) => void;
  selected?: NotifyRef | undefined;
  onSelect: (notify: NotifyRef | undefined) => void;
}

type MenuAt =
  | { kind: "notify"; row: EventRow; x: number; y: number }
  | { kind: "track"; track: string; frame: number; x: number; y: number };

export function Timeline({ info, playback, onSeek, onEdit, selected, onSelect }: Props) {
  const area = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(600);
  const [zoomed, setZoomed] = useState<TimeScale>();
  const [open, setOpen] = useState(true);
  const [menu, setMenu] = useState<MenuAt>();
  const [prompt, setPrompt] = useState<PromptSpec<never>>();
  const [clipboard, setClipboard] = useState<string>();
  const menuRoot = useRef<HTMLDivElement>(null);
  useDismiss(menuRoot, menu !== undefined, () => setMenu(undefined));
  const scale = zoomed ?? fitScale(info.frames, width);
  const whole = info.kind === "text";
  const tracks = useMemo(() => (info.tracks.length > 0 ? info.tracks : ["1"]), [info.tracks]);
  const rows = useMemo(() => lanes(tracks, info.events), [tracks, info.events]);

  useEffect(() => {
    const el = area.current;
    if (el === null || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => setWidth(el.clientWidth || 600));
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
      aria-label="Notifies timeline"
      onKeyDown={(e) => {
        if ((e.key === "Delete" || e.key === "Backspace") && selectedRow !== undefined) {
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
        {["Curves", "Tracks"].map((g) => (
          <div key={g} className="cn-anim-group" title={NOT_YET}>
            <Icon name="caretRight" size={10} /> {g}
          </div>
        ))}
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
        <div className="cn-tl-band" />
        <div className="cn-tl-band" />
        <div className="cn-tl-playhead" aria-hidden style={{ left: head }} />
      </div>
      {menu !== undefined && (
        <div ref={menuRoot}>
          <MenuList
            label={menu.kind === "notify" ? "Notify" : "Notify track"}
            items={menu.kind === "notify" ? notifyMenu(menu.row) : trackMenu(menu.track, menu.frame)}
            style={{ position: "fixed", left: menu.x, top: menu.y }}
            onDone={() => setMenu(undefined)}
          />
        </div>
      )}
      {prompt !== undefined && <Prompt spec={prompt} onClose={() => setPrompt(undefined)} />}
    </div>
  );
}
