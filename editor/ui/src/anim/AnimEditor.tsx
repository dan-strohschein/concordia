// The Animation Sequence editor (M20 20.4, ADR-0420), laid out like Unreal's: the toolbar, Asset
// Details | Skeleton Tree on the left, the viewport, Details | Preview Scene Settings on the right,
// and the timeline with its transport over the Asset Browser at the bottom. Every divider drags and
// remembers its place. Edits save at once (there is no Save); the tab re-reads on edit and asset
// events. Imported clips are read-only until Create Editable Copy.
import { useCallback, useEffect, useRef, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { Icon } from "../icons/Icon";
import { Button } from "../ui/Button";
import { dropdown, type MenuItem, MenuList, useDismiss } from "../ui/Menu";
import { Splitter, usePaneSize } from "../ui/Splitter";
import "../ui/styles";
import { AnimViewport } from "./AnimViewport";
import { type AnimView, type ClipInfo, clipName, copyPath, DEFAULT_VIEW, loadClip } from "./clip";
import { type Playback, STOPPED, tick, type Timing } from "./playback";
import { Transport, transportKey } from "./Transport";

interface Props {
  session: EditorSession;
  /** The clip: a `.clip.ron` path or `asset:<id>#clip/<name>`. */
  clip: string;
  shown: boolean;
  /** Opens another clip's tab (the editable copy). */
  onOpenClip?: (ref: string) => void;
}

const NOT_YET = "Not yet";
const CREATE_ASSET = ["Animation", "Pose Asset", "Montage", "Blend Space", "Blend Space 1D", "Aim Offset"];

/** The clips' model files by clip reference (`anim.clips`), for copies and reimports. */
type Files = Record<string, string>;

export function AnimEditor({ session, clip, shown, onOpenClip }: Props) {
  const [info, setInfo] = useState<ClipInfo>();
  const [error, setError] = useState<string>();
  const [files, setFiles] = useState<Files>({});
  const [playback, setPlayback] = useState<Playback>(STOPPED);
  const [view, setView] = useState<AnimView>(DEFAULT_VIEW);
  const [revision, setRevision] = useState(0);
  const [left, setLeft] = usePaneSize("anim.left", 240, 160, 520);
  const [right, setRight] = usePaneSize("anim.right", 280, 180, 560);
  const [bottom, setBottom] = usePaneSize("anim.bottom", 220, 120, 600);
  const [browser, setBrowser] = usePaneSize("anim.browser", 300, 180, 640);
  const browserPane = useRef<HTMLElement>(null);

  const refresh = useCallback(() => {
    loadClip(session, clip).then(
      (next) => {
        setInfo(next);
        setError(undefined);
        setRevision((r) => r + 1);
      },
      (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
    );
  }, [session, clip]);
  useEffect(refresh, [refresh]);
  useEffect(
    () =>
      session.onEvent((event) => {
        if (event.topic === "edit" || event.topic === "asset") refresh();
      }),
    [session, refresh],
  );
  useEffect(() => {
    session.call<{ clips: { clip: string; file: string }[] }>("anim.clips", {}).then(
      (r) => setFiles(Object.fromEntries(r.clips.map((c) => [c.clip, c.file]))),
      () => setFiles({}),
    );
  }, [session, revision]);

  const timing: Timing = { rate: info?.rate ?? 30, frames: info?.frames ?? 1 };
  usePlaybackClock(playback.playing && shown, timing, setPlayback);

  if (info === undefined) return <p className="cn-anim-loading">{error === undefined ? "Opening…" : error}</p>;

  const copy = async () => {
    const first = copyPath(clip, files[clip]);
    for (const path of [first, ...[2, 3, 4, 5].map((n) => first.replace(/\.clip\.ron$/, `_${n}.clip.ron`))]) {
      try {
        await session.call("anim.clip_copy", { clip, path, actor: EDITOR_ACTOR });
        onOpenClip?.(path);
        return;
      } catch (e) {
        if (!(e instanceof Error) || !e.message.includes("already exists")) {
          setError(e instanceof Error ? e.message : String(e));
          return;
        }
      }
    }
    setError(`every copy name next to ${first} is taken`);
  };
  const reimport = () => {
    const file = files[clip];
    if (file !== undefined)
      session.call("asset.import", { path: file }).then(refresh, (e: unknown) => setError(String(e)));
  };

  return (
    <div
      className="cn-anim"
      aria-label={`Animation: ${clip}`}
      tabIndex={-1}
      onKeyDown={(e) => {
        if ((e.target as HTMLElement).closest("input, textarea, select") !== null) return;
        const next = transportKey(e.key, playback, timing);
        if (next === undefined) return;
        e.preventDefault();
        setPlayback(next);
      }}
    >
      <div role="toolbar" aria-label="Animation toolbar" className="cn-anim-toolbar">
        <DropButton
          label="Create Asset"
          icon="add"
          items={CREATE_ASSET.map((label) => ({ label, enabled: false, hint: NOT_YET, run: () => undefined }))}
        />
        <Button onClick={() => browserPane.current?.focus()}>
          <Icon name="folder" size={12} /> Browse
        </Button>
        <Button disabled title={NOT_YET}>
          <Icon name="entity" size={12} /> Preview Mesh
        </Button>
        <Button disabled={!info.read_only} onClick={() => void copy()}>
          <Icon name="copy" size={12} /> Create Editable Copy
        </Button>
        <Button disabled title={NOT_YET}>
          <Icon name="key" size={12} /> Key
        </Button>
        <Button disabled title={NOT_YET}>
          <Icon name="record" size={12} /> Auto Key
        </Button>
        <Button disabled={!info.read_only || files[clip] === undefined} onClick={reimport}>
          <Icon name="redo" size={12} /> Reimport Animation
        </Button>
        <span className="cn-anim-spacer" />
        <div role="radiogroup" aria-label="Editor mode" className="cn-mat-segment">
          <button role="radio" aria-checked="true">
            Animation
          </button>
          <button role="radio" aria-checked="false" disabled title={NOT_YET}>
            Blueprint
          </button>
        </div>
      </div>
      {info.read_only && (
        <div role="note" className="cn-anim-banner">
          <Icon name="warning" size={14} />
          <span>
            {clipName(clip)} is imported{files[clip] === undefined ? "" : ` from ${files[clip]}`}: its motion is
            read-only. Notifies can still be edited.
          </span>
          <Button variant="primary" onClick={() => void copy()}>
            Create Editable Copy
          </Button>
        </div>
      )}
      {error !== undefined && (
        <p role="alert" className="cn-anim-error-bar">
          {error}
        </p>
      )}
      <div className="cn-anim-top">
        <aside className="cn-anim-pane" style={{ width: left }} aria-label="Asset Details">
          <PaneTabs tabs={["Asset Details", "Skeleton Tree"]}>
            {(tab) => (tab === "Asset Details" ? <AssetDetails clip={clip} info={info} /> : <BoneList info={info} />)}
          </PaneTabs>
        </aside>
        <Splitter
          orientation="vertical"
          label="Resize the left panel"
          size={left}
          min={160}
          max={520}
          onSize={setLeft}
        />
        <section className="cn-anim-centre" aria-label="Viewport">
          <AnimViewport
            session={session}
            clip={clip}
            frame={playback.frame}
            playing={playback.playing}
            view={view}
            onView={setView}
            shown={shown}
            revision={revision}
          />
        </section>
        <Splitter
          orientation="vertical"
          label="Resize the right panel"
          size={right}
          min={180}
          max={560}
          onSize={setRight}
          grows={-1}
        />
        <aside className="cn-anim-pane" style={{ width: right }} aria-label="Details">
          <PaneTabs tabs={["Details", "Preview Scene Settings"]}>
            {(tab) => <p className="cn-anim-empty">{tab === "Details" ? "Select a bone or a notify." : NOT_YET}</p>}
          </PaneTabs>
        </aside>
      </div>
      <Splitter
        orientation="horizontal"
        label="Resize the timeline"
        size={bottom}
        min={120}
        max={600}
        onSize={setBottom}
        grows={-1}
      />
      <div className="cn-anim-bottom" style={{ height: bottom }}>
        <section className="cn-anim-timeline" aria-label="Timeline">
          <div className="cn-anim-groups">
            {["Notifies", "Curves", "Tracks"].map((g) => (
              <div key={g} className="cn-anim-group">
                <Icon name="caretRight" size={10} /> {g}
              </div>
            ))}
          </div>
          <div className="cn-anim-infobar">
            <Transport playback={playback} timing={timing} onChange={setPlayback} />
            <span aria-label="Frame" className="cn-anim-frame">
              {playback.frame.toFixed(playback.playing ? 1 : 0)} / {timing.frames}
            </span>
            <span className="cn-anim-rate">
              {timing.rate} fps · {(timing.frames / timing.rate).toFixed(2)} s
            </span>
          </div>
        </section>
        <Splitter
          orientation="vertical"
          label="Resize the Asset Browser"
          size={browser}
          min={180}
          max={640}
          onSize={setBrowser}
          grows={-1}
        />
        <aside
          ref={browserPane}
          tabIndex={-1}
          className="cn-anim-pane"
          style={{ width: browser }}
          aria-label="Asset Browser"
        >
          <div className="cn-anim-pane-title">Asset Browser</div>
        </aside>
      </div>
    </div>
  );
}

/** Ticks `setPlayback` every animation frame while `running`. */
function usePlaybackClock(running: boolean, timing: Timing, setPlayback: (f: (p: Playback) => Playback) => void) {
  const { rate, frames } = timing;
  useEffect(() => {
    if (!running) return;
    let last: number | undefined;
    let handle = requestAnimationFrame(function frame(now) {
      if (last !== undefined) {
        const seconds = (now - last) / 1000;
        setPlayback((p) => tick(p, seconds, { rate, frames }));
      }
      last = now;
      handle = requestAnimationFrame(frame);
    });
    return () => cancelAnimationFrame(handle);
  }, [running, rate, frames, setPlayback]);
}

function DropButton({ label, icon, items }: { label: string; icon: "add"; items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useDismiss(root, open, () => setOpen(false));
  return (
    <div ref={root} style={{ position: "relative" }}>
      <Button aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name={icon} size={12} /> {label} <Icon name="caretDown" size={10} />
      </Button>
      {open && <MenuList label={label} items={items} style={dropdown} onDone={() => setOpen(false)} />}
    </div>
  );
}

function PaneTabs<T extends string>({ tabs, children }: { tabs: readonly T[]; children: (tab: T) => React.ReactNode }) {
  const [active, setActive] = useState<T>(tabs[0] as T);
  return (
    <>
      <div role="tablist" className="cn-anim-panetabs">
        {tabs.map((t) => (
          <button key={t} role="tab" aria-selected={t === active} onClick={() => setActive(t)}>
            {t}
          </button>
        ))}
      </div>
      <div role="tabpanel" aria-label={active} className="cn-anim-panebody">
        {children(active)}
      </div>
    </>
  );
}

function AssetDetails({ clip, info }: { clip: string; info: ClipInfo }) {
  const rows: [string, string][] = [
    [info.kind === "text" ? "Path" : "Asset", clip],
    ["Kind", info.kind === "text" ? "Editable" : "Imported (read-only)"],
    ["Frame Rate", `${info.rate} fps`],
    ["Number of Frames", String(info.frames)],
    ["Length", `${(info.frames / info.rate).toFixed(3)} s`],
    ...(info.looping === null || info.looping === undefined
      ? []
      : [["Loop", info.looping ? "Yes" : "No"] as [string, string]]),
    ...(info.source ? [["Source", info.source] as [string, string]] : []),
    ...(info.preview_mesh ? [["Preview Mesh", info.preview_mesh] as [string, string]] : []),
  ];
  return (
    <dl className="cn-anim-details">
      {rows.map(([k, v]) => (
        <div key={k}>
          <dt>{k}</dt>
          <dd title={v}>{v}</dd>
        </div>
      ))}
    </dl>
  );
}

function BoneList({ info }: { info: ClipInfo }) {
  if (info.bones.length === 0) return <p className="cn-anim-empty">No animated bones.</p>;
  return (
    <ul className="cn-anim-bones">
      {info.bones.map((b) => (
        <li key={b.bone}>
          <Icon name="rig" size={12} /> {b.bone}
        </li>
      ))}
    </ul>
  );
}
