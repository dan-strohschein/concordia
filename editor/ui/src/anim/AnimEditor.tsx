// The Animation Sequence editor (M20 20.4, ADR-0420), laid out like Unreal's: the toolbar, Asset
// Details | Skeleton Tree on the left, the viewport, Details | Preview Scene Settings on the right,
// and the timeline with its transport over the Asset Browser at the bottom. Every divider drags and
// remembers its place. Edits save at once (there is no Save); the tab re-reads on edit and asset
// events. Imported clips are read-only until Create Editable Copy.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { Icon, type IconName } from "../icons/Icon";
import { Button } from "../ui/Button";
import { dropdown, type MenuItem, MenuList, useDismiss } from "../ui/Menu";
import { Splitter, usePaneSize } from "../ui/Splitter";
import "../ui/styles";
import { AssetBrowser } from "./AssetBrowser";
import { AnimViewport } from "./AnimViewport";
import {
  type AnimView,
  type ClipInfo,
  clipName,
  copyPath,
  DEFAULT_SCENE,
  DEFAULT_VIEW,
  loadClip,
  type RenderResult,
  type SceneSettings,
} from "./clip";
import { AssetDetails, BoneDetails, ChannelDetails, type LayerPart, LayerDetails, NotifyDetails } from "./Details";
import { type Playback, seek, setSpeed, STOPPED, tick, type Timing } from "./playback";
import { PreviewSettings } from "./PreviewSettings";
import type { Skeleton } from "./skeleton";
import { SkeletonTree } from "./SkeletonTree";
import type { RigChannel } from "./timeline/AddCurve";
import { useCurveSamples } from "./timeline/CurveEditor";
import type { Key } from "./timeline/keys";
import { type NotifyRef, Timeline } from "./timeline/Timeline";
import { Transport, transportKey } from "./Transport";
import { useBoneLayer } from "./useBoneLayer";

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

/** A `project.files` row. */
interface ProjectFile {
  path: string;
  kind: string;
  asset: string | null;
}

const NO_CONTROLS: Record<string, number> = {};
const NO_PARTS: LayerPart[] = [];

/** Values changed in Details but not keyed: control channels and bone layer channels. */
interface Pending {
  frame: number;
  controls: Record<string, number>;
  layers: Record<string, number>;
}
const NO_KEYS: Key[] = [];

/** A model the Preview Mesh menu offers. */
interface Model {
  path: string;
  asset: string;
}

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
  const [selected, setSelected] = useState<string>();
  const [notify, setNotify] = useState<NotifyRef>();
  const [previewing, setPreviewing] = useState<string>();
  const [meshOverride, setMeshOverride] = useState<string>();
  const [drawn, setDrawn] = useState<string>();
  const [skeleton, setSkeleton] = useState<Skeleton>();
  const [scene, setScene] = useState<SceneSettings>(DEFAULT_SCENE);
  const [projectFiles, setProjectFiles] = useState<ProjectFile[]>([]);
  const [channel, setChannel] = useState<string>();
  const [rigChannels, setRigChannels] = useState<RigChannel[]>([]);
  const [pending, setPending] = useState<Pending>();
  const [autoKey, setAutoKey] = useState(false);
  const onRendered = useCallback((r: RenderResult) => setDrawn(r.mesh), []);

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

  useEffect(() => {
    if (drawn === undefined) return;
    session.call<Skeleton>("anim.skeleton", { asset: drawn }).then(setSkeleton, () => setSkeleton(undefined));
  }, [session, drawn]);
  useEffect(() => {
    session.call<{ files: ProjectFile[] }>("project.files").then(
      (r) => setProjectFiles(r.files),
      () => setProjectFiles([]),
    );
  }, [session, revision]);
  const models = useMemo<Model[]>(
    () =>
      projectFiles.flatMap((f) =>
        f.kind === "model" && f.asset !== null ? [{ path: f.path, asset: `asset:${f.asset}` }] : [],
      ),
    [projectFiles],
  );
  const rigPath = projectFiles.find((f) => f.asset !== null && `asset:${f.asset}` === info?.rig)?.path;
  useEffect(() => {
    if (rigPath === undefined) return;
    session.call<{ channels: RigChannel[] }>("rig.read", { path: rigPath }).then(
      (r) => setRigChannels(r.channels),
      () => setRigChannels([]),
    );
  }, [session, rigPath, revision]);
  const frameNow = Math.round(playback.frame);
  // Previewed control values hold until keyed or until the playhead leaves their frame.
  const held = pending !== undefined && pending.frame === frameNow ? pending : undefined;
  const controls = held?.controls ?? NO_CONTROLS;
  const layerPreview = held?.layers ?? NO_CONTROLS;
  const channelKeys =
    channel === undefined ? undefined : (info?.curves as Record<string, Key[]> | undefined)?.[channel];
  const probe = useMemo(() => [frameNow], [frameNow]);
  const sampled = useCurveSamples(session, channelKeys ?? NO_KEYS, probe)?.[0];
  const animated = useMemo(() => new Set(info?.bones.map((b) => b.bone) ?? []), [info]);
  const parts = useMemo(
    () => (info?.bones.find((b) => b.bone === selected)?.parts.map((p) => p.part) ?? NO_PARTS) as LayerPart[],
    [info, selected],
  );
  const layered = info?.kind === "text" && Object.keys(info.layers ?? {}).length > 0;
  const boneNow = useBoneLayer(
    session,
    clip,
    selected !== undefined && animated.has(selected) ? selected : undefined,
    frameNow,
    revision,
    layered,
  );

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
  /** Keys control values (curves) and bone layer values (layers) at the playhead. */
  const keyNow = async (values: { controls?: Record<string, number>; layers?: Record<string, number> }) => {
    try {
      for (const [target, set] of [
        ["curves", values.controls],
        ["layers", values.layers],
      ] as const) {
        if (set === undefined || Object.keys(set).length === 0) continue;
        await session.call("anim.key_set", {
          path: clip,
          target,
          keys: Object.entries(set).map(([name, value]) => ({ channel: name, frame: frameNow, value })),
          actor: EDITOR_ACTOR,
        });
      }
      setPending(undefined);
      refresh();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  const hold = (change: Partial<Pick<Pending, "controls" | "layers">>) =>
    setPending({
      frame: frameNow,
      controls: { ...controls, ...change.controls },
      layers: { ...layerPreview, ...change.layers },
    });
  const setControl = (name: string, value: number) => {
    if (autoKey) void keyNow({ controls: { [name]: value } });
    else hold({ controls: { [name]: value } });
  };
  const setLayer = (name: string, value: number) => {
    if (autoKey) void keyNow({ layers: { ...layerPreview, [name]: value } });
    else hold({ layers: { [name]: value } });
  };
  const unkeyed = Object.keys(controls).length + Object.keys(layerPreview).length;
  const apply = (edits: unknown[]) =>
    session
      .call("anim.clip_apply", { clip, edits, actor: EDITOR_ACTOR })
      .then(refresh, (e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  const chooseMesh = (asset: string) => {
    if (info.kind === "text") void apply([{ SetHeader: { preview_mesh: asset } }]);
    else setMeshOverride(asset);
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
        <DropButton
          label="Preview Mesh"
          icon="entity"
          items={models.map((m) => ({
            label: m.path.slice(m.path.lastIndexOf("/") + 1),
            hint: m.path,
            checked: m.asset === drawn,
            run: () => chooseMesh(m.asset),
          }))}
        />
        <Button disabled={!info.read_only} onClick={() => void copy()}>
          <Icon name="copy" size={12} /> Create Editable Copy
        </Button>
        <Button
          disabled={info.kind !== "text" || unkeyed === 0}
          title="Key the previewed control and bone values at the playhead"
          onClick={() => void keyNow({ controls, layers: layerPreview })}
        >
          <Icon name="key" size={12} /> Key
        </Button>
        <Button
          disabled={info.kind !== "text"}
          aria-pressed={autoKey}
          className={autoKey ? "cn-anim-autokey" : undefined}
          title="Key each control or bone change as it is made"
          onClick={() => setAutoKey(!autoKey)}
        >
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
            {(tab) =>
              tab === "Asset Details" ? (
                <AssetDetails clip={clip} info={info} onHeader={(change) => void apply([{ SetHeader: change }])} />
              ) : (
                <SkeletonTree
                  bones={skeleton?.bones ?? []}
                  animated={animated}
                  selected={selected}
                  onSelect={(bone) => {
                    setSelected(bone);
                    setNotify(undefined);
                    setChannel(undefined);
                  }}
                />
              )
            }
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
          {previewing !== undefined && (
            <div className="cn-anim-previewing" role="status">
              Previewing {clipName(previewing)}
              <Button onClick={() => setPreviewing(undefined)}>Stop</Button>
            </div>
          )}
          <AnimViewport
            session={session}
            clip={previewing ?? clip}
            frame={playback.frame}
            playing={playback.playing}
            view={view}
            onView={setView}
            shown={shown}
            revision={revision}
            mesh={meshOverride}
            scene={scene}
            controls={controls}
            layers={info.kind === "text" ? layerPreview : undefined}
            selected={selected}
            onRendered={onRendered}
            onPick={setSelected}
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
            {(tab) =>
              tab === "Details" ? (
                notifyRow(info, notify) !== undefined ? (
                  <NotifyDetails row={notifyRow(info, notify)} rate={info.rate} />
                ) : channel !== undefined && channelKeys !== undefined ? (
                  <ChannelDetails
                    channel={channel}
                    frame={frameNow}
                    value={controls[channel] ?? sampled}
                    previewing={controls[channel] !== undefined}
                    readOnly={info.kind !== "text"}
                    onValue={(v) => setControl(channel, v)}
                  />
                ) : selected !== undefined && animated.has(selected) ? (
                  <LayerDetails
                    bone={selected}
                    frame={frameNow}
                    pose={boneNow.pose}
                    parts={parts}
                    values={{ ...boneNow.values, ...layerPreview }}
                    previewing={new Set(Object.keys(layerPreview))}
                    readOnly={info.kind !== "text"}
                    onLive={(c, v) => hold({ layers: { [c]: v } })}
                    onValue={setLayer}
                  />
                ) : (
                  <BoneDetails
                    bone={skeleton?.bones.find((b) => b.name === selected)}
                    parent={parentName(skeleton, selected)}
                  />
                )
              ) : (
                <PreviewSettings
                  scene={scene}
                  onScene={(change) => setScene((s) => ({ ...s, ...change }))}
                  speed={playback.speed}
                  onSpeed={(speed) => setPlayback((p) => setSpeed(p, speed))}
                />
              )
            }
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
          <Timeline
            session={session}
            info={info}
            rigChannels={rigChannels}
            channel={channel}
            bone={selected}
            onBone={(b) => {
              setSelected(b);
              setNotify(undefined);
              setChannel(undefined);
            }}
            onChannel={(c) => {
              setChannel(c);
              if (c !== undefined) setNotify(undefined);
            }}
            playback={playback}
            onSeek={(frame) => setPlayback((p) => seek(p, frame, timing))}
            onEdit={(edits) => void apply(edits)}
            selected={notify}
            onSelect={(n) => {
              setNotify(n);
              if (n !== undefined) setChannel(undefined);
            }}
          />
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
          <AssetBrowser
            session={session}
            mesh={drawn}
            current={clip}
            previewing={previewing}
            onPreview={setPreviewing}
            onOpen={(ref) => (ref === clip ? setPreviewing(undefined) : onOpenClip?.(ref))}
            revision={revision}
          />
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

function DropButton({ label, icon, items }: { label: string; icon: IconName; items: MenuItem[] }) {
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

/** Tabs over one pane (Details | Preview Scene Settings); the panel is `children(active)`. */
export function PaneTabs<T extends string>({
  tabs,
  children,
}: {
  tabs: readonly T[];
  children: (tab: T) => React.ReactNode;
}) {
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

/** The selected notify's row, while it exists. */
function notifyRow(info: ClipInfo, at: NotifyRef | undefined) {
  return at === undefined ? undefined : info.events.find((e) => e.name === at.name && e.index === at.index);
}

/** The selected bone's parent's name. */
function parentName(skeleton: Skeleton | undefined, bone: string | undefined): string | undefined {
  const at = skeleton?.bones.find((b) => b.name === bone)?.parent;
  return typeof at === "number" ? skeleton?.bones[at]?.name : undefined;
}
