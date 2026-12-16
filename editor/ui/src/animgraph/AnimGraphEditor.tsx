// The Animation Blueprint editor (M20 20.12–20.14, ADR-0422), laid out like Unreal's: the toolbar
// (Compile as a live status, Find, Tidy), the live viewport over My Blueprint on the left, the open
// graph with its breadcrumbs in the centre (the AnimGraph, a State Machine, or a state's graph),
// Details | Preview Scene Settings on the right over Anim Preview Editor | Asset Browser. Every
// gesture is one `animgraph.apply` (one undo step); the graph is written while it doesn't compile
// yet, and the tab re-reads on edit and asset events. The last preview's report (weights, active
// states, cross-fades) reaches the cards and wires through `LiveContext`.
import { useCallback, useEffect, useMemo, useState } from "react";

import { PaneTabs } from "../anim/AnimEditor";
import { AssetBrowser } from "../anim/AssetBrowser";
import { type AnimView, DEFAULT_SCENE, DEFAULT_VIEW, type SceneSettings } from "../anim/clip";
import { PreviewSettings } from "../anim/PreviewSettings";
import type { MethodAnimClipsResult } from "../api/generated/MethodAnimClipsResult";
import type { MethodAnimgraphApplyResult } from "../api/generated/MethodAnimgraphApplyResult";
import type { MethodAnimgraphReadResult } from "../api/generated/MethodAnimgraphReadResult";
import type { MethodAnimgraphValidateResult } from "../api/generated/MethodAnimgraphValidateResult";
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { Icon } from "../icons/Icon";
import { widgetFor, type Widget } from "../inspector/widgets";
import { Button } from "../ui/Button";
import { Splitter, usePaneSize } from "../ui/Splitter";
import "../ui/styles";
import { AnimGraphViewport, type PreviewResult } from "./AnimGraphViewport";
import { AnimPreviewEditor } from "./AnimPreviewEditor";
import {
  type AnimGraph,
  type AnimGraphDiagnostic,
  type AnimGraphEdit,
  addEdits,
  clipLabel,
  compile,
  freshName,
  freshNode,
  fromJson,
  isName,
  LABELS,
  pinEdits,
  tidyEdits,
  type Variant,
} from "./graphModel";
import { MachineCanvas, type MachinePick } from "./MachineCanvas";
import { StateDetails, TransitionDetails } from "./MachineDetails";
import {
  addStateEdits,
  freshState,
  machineOf,
  pinStateEdits,
  poseView,
  type Scope,
  scopeExists,
  tidyMachineEdits,
  TOP,
} from "./machineModel";
import { inputsOf, type Live, LiveContext, liveOf, LivePlayer, type LiveValues } from "./livePreview";
import { ANIM_GRAPH, MyBlueprint, VariableDetails } from "./MyBlueprint";
import { NodeDetails } from "./NodeDetails";
import { type CanvasRequests, PoseCanvas } from "./PoseCanvas";

interface Props {
  session: EditorSession;
  /** The `.animgraph.ron` file. */
  path: string;
  shown: boolean;
}

interface Loaded {
  graph: AnimGraph;
  diagnostics: AnimGraphDiagnostic[];
  nodeWidget: Widget;
  transitionWidget: Widget;
}

/** What Details shows: a node, a variable, or (in a State Machine) a state or a transition. */
type Selection = { node: string } | { variable: string } | { state: string } | { transition: number } | undefined;

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

async function load(session: EditorSession, path: string): Promise<Loaded> {
  const [read, schema] = await Promise.all([
    session.call<MethodAnimgraphReadResult>("animgraph.read", { path }),
    session.schema("AnimGraph") as Promise<Record<string, unknown>>,
  ]);
  const defs = (schema["$defs"] as Record<string, unknown> | undefined) ?? {};
  return {
    graph: fromJson(read.graph),
    diagnostics: read.diagnostics,
    nodeWidget: widgetFor(defs["AnimNode"], defs),
    transitionWidget: widgetFor(defs["StateTransition"], defs),
  };
}

export function AnimGraphEditor({ session, path, shown }: Props) {
  const [loaded, setLoaded] = useState<Loaded>();
  const [error, setError] = useState<string>();
  const [revision, setRevision] = useState(0);
  const [selection, setSelection] = useState<Selection>();
  const [scope, setScope] = useState<Scope>(TOP);
  const [view, setView] = useState<AnimView>(DEFAULT_VIEW);
  const [scene, setScene] = useState<SceneSettings>(DEFAULT_SCENE);
  const [clips, setClips] = useState<string[]>([]);
  const [requests, setRequests] = useState<CanvasRequests>({ refit: 0, find: "", findNext: 0 });
  const [problemsShown, setProblemsShown] = useState(false);
  const [left, setLeft] = usePaneSize("animgraph.left", 300, 200, 560);
  const [right, setRight] = usePaneSize("animgraph.right", 300, 200, 560);
  const [viewportHeight, setViewportHeight] = useState(260);
  const [browserHeight, setBrowserHeight] = usePaneSize("animgraph.browser", 240, 120, 600);
  const player = useMemo(() => new LivePlayer(), []);
  const [liveValues, setLiveValues] = useState<LiveValues>({});
  const [playing, setPlaying] = useState(true);
  const [speed, setSpeed] = useState(1);
  const [nudge, setNudge] = useState(0);
  const [live, setLive] = useState<Live>();
  const [time, setTime] = useState<number>();
  const onPreview = useCallback((r: PreviewResult) => {
    setLive(liveOf(r));
    setTime(r.time);
  }, []);

  const refresh = useCallback(() => {
    load(session, path).then(
      (next) => {
        setLoaded(next);
        setRevision((r) => r + 1);
      },
      (e: unknown) => setError(message(e)),
    );
  }, [session, path]);
  useEffect(refresh, [refresh]);
  useEffect(
    () =>
      session.onEvent((event) => {
        if (event.topic === "edit" || event.topic === "asset") refresh();
      }),
    [session, refresh],
  );
  useEffect(() => {
    session.call<MethodAnimClipsResult>("anim.clips", {}).then(
      (r) => setClips(r.clips.map((c) => c.clip)),
      () => setClips([]),
    );
  }, [session, revision]);

  /** Applies a gesture's edits as one undo step; the edit event re-reads the graph. */
  const apply = useCallback(
    (edits: AnimGraphEdit[]) => {
      if (edits.length === 0) return;
      session.call<MethodAnimgraphApplyResult>("animgraph.apply", { path, edits, actor: EDITOR_ACTOR }).then(
        (r) => {
          setError(undefined);
          setLoaded((l) => (l === undefined ? l : { ...l, diagnostics: r.diagnostics }));
        },
        (e: unknown) => setError(message(e)),
      );
    },
    [session, path],
  );
  const validate = useCallback(
    (graph: AnimGraph) =>
      session.call<MethodAnimgraphValidateResult>("animgraph.validate", { graph }).then((r) => r.diagnostics),
    [session],
  );

  const graph = loaded?.graph;
  const diagnostics = useMemo(() => loaded?.diagnostics ?? [], [loaded]);
  const compiled = useMemo(() => (graph === undefined ? undefined : compile(graph, diagnostics)), [graph, diagnostics]);
  // A rename or delete may take the open graph away: fall back to the AnimGraph.
  const open = graph !== undefined && scopeExists(graph, scope) ? scope : TOP;
  const pose = useMemo(() => (graph === undefined ? undefined : poseView(graph, open)), [graph, open]);
  const inputs = useMemo(() => (graph === undefined ? {} : inputsOf(graph, liveValues)), [graph, liveValues]);

  if (loaded === undefined || graph === undefined || compiled === undefined || pose === undefined)
    return <p className="cn-anim-loading">{error ?? "Opening…"}</p>;

  const openScope = (next: Scope) => {
    setScope(next);
    setSelection(undefined);
  };
  /** Adds a node to the open pose graph; the first node of an empty state becomes its pose. */
  const addNode = (variant: Variant, where?: { x: number; y: number }, clip?: string) => {
    const node = freshNode(variant, clip ?? clips[0]);
    if (node === undefined) {
      setError("A Sequence Player needs an animation: import one first.");
      return;
    }
    const name = freshName(graph, variant === "Clip" ? clipLabel(clip ?? clips[0] ?? "clip") : LABELS[variant]);
    const at = where ?? { x: -300, y: pose.nodes.size * 40 };
    const slot = pose.slot;
    const pins = pinEdits(graph, pose);
    if (slot !== undefined && pose.output === "")
      apply([
        ...pins,
        { AddNode: { name, node, at: [Math.round(at.x), Math.round(at.y)] as unknown as never[] } },
        { Connect: { node: slot.node, pin: slot.pin, child: name } },
      ]);
    else apply([...pins, ...addEdits(graph, node, name, at)]);
    setSelection({ node: name });
  };
  /** Adds a state to the open machine; from a clip, with a Sequence Player playing it. */
  const addState = (where?: { x: number; y: number }, clip?: string) => {
    if (open.kind !== "machine") return;
    const m = machineOf(graph, open.machine);
    if (m === undefined) return;
    const base = clip === undefined ? "State" : clipLabel(clip).replace(/[^A-Za-z0-9_-]/g, "_");
    const state = freshState(m, isName(base) ? base : "State");
    const at = where ?? { x: 0, y: Object.keys(m.states).length * 90 };
    const pins = pinStateEdits(graph, open.machine);
    if (clip === undefined) apply([...pins, ...addStateEdits(open.machine, state, at)]);
    else {
      const node = freshName(graph, clipLabel(clip));
      apply([
        ...pins,
        { AddNode: { name: node, node: { Clip: { clip } } } },
        ...addStateEdits(open.machine, state, at, node),
      ]);
    }
    setSelection({ state });
  };
  const restart = () => {
    player.restart();
    setLiveValues({});
    setNudge((n) => n + 1);
  };
  const fire = (name: string) => {
    player.fire(name);
    if (!playing) setNudge((n) => n + 1);
  };
  const tidy = () => {
    setRequests((r) => ({ ...r, refit: r.refit + 1 }));
    apply(open.kind === "machine" ? tidyMachineEdits(graph, open.machine) : tidyEdits(graph, pose));
  };

  const status = compiled.status;
  const statusLabel = status === "ok" ? "Compiled" : status === "warn" ? "Compiled with warnings" : "Compile errors";
  const selectedNode = selection !== undefined && "node" in selection ? selection.node : undefined;
  const machinePick: MachinePick =
    selection !== undefined && ("state" in selection || "transition" in selection) ? selection : undefined;
  return (
    <LiveContext.Provider value={status === "error" ? undefined : live}>
      <div className="cn-anim cn-animgraph" aria-label={`Animation Blueprint: ${path}`}>
        <div role="toolbar" aria-label="Animation Blueprint toolbar" className="cn-anim-toolbar">
          <div style={{ position: "relative" }}>
            <Button
              className="cn-animgraph-compile"
              data-status={status}
              aria-expanded={problemsShown}
              title="The graph compiles as you edit: click for its problems"
              onClick={() => setProblemsShown(!problemsShown)}
            >
              <Icon name={status === "error" ? "compileError" : status === "warn" ? "warning" : "compiled"} size={14} />
              Compile
            </Button>
            {problemsShown && (
              <div role="dialog" aria-label="Compiler Results" className="cn-animgraph-problems">
                <div className="cn-anim-section">{statusLabel}</div>
                {compiled.problems.length === 0 ? (
                  <p className="cn-anim-hint">No problems.</p>
                ) : (
                  <ul>
                    {compiled.problems.map((p, i) => (
                      <li key={i}>{p}</li>
                    ))}
                  </ul>
                )}
              </div>
            )}
          </div>
          <span className="cn-animgraph-status" data-status={status} role="status" aria-label="Compile status">
            {statusLabel}
          </span>
          <label className="cn-animgraph-find">
            <Icon name="inspect" size={12} />
            <input
              aria-label="Find"
              placeholder="Find"
              value={requests.find}
              onChange={(e) => setRequests((r) => ({ ...r, find: e.target.value }))}
              onKeyDown={(e) => e.key === "Enter" && setRequests((r) => ({ ...r, findNext: r.findNext + 1 }))}
            />
          </label>
          <span className="cn-anim-spacer" />
          <Button title="Lays the open graph out again" onClick={tidy}>
            Tidy
          </Button>
        </div>
        {error !== undefined && (
          <p role="alert" className="cn-anim-error-bar">
            {error}
            <Button onClick={() => setError(undefined)}>Dismiss</Button>
          </p>
        )}
        <div className="cn-anim-top">
          <aside
            className="cn-anim-pane cn-animgraph-left"
            style={{ width: left }}
            aria-label="Viewport and My Blueprint"
          >
            <section className="cn-animgraph-viewport" style={{ height: viewportHeight }} aria-label="Viewport">
              <AnimGraphViewport
                session={session}
                path={path}
                playable={status !== "error"}
                reason={status === "error" ? (compiled.problems[0] ?? undefined) : undefined}
                view={view}
                onView={setView}
                scene={scene}
                shown={shown}
                revision={revision}
                onPreview={onPreview}
                player={player}
                inputs={inputs}
                playing={playing}
                speed={speed}
                nudge={nudge}
              />
            </section>
            <Splitter
              orientation="horizontal"
              label="Resize the viewport"
              size={viewportHeight}
              min={120}
              max={600}
              onSize={setViewportHeight}
            />
            <MyBlueprint
              graph={graph}
              open={open}
              onOpen={openScope}
              selected={selection !== undefined && "variable" in selection ? selection.variable : undefined}
              onSelect={(variable) => setSelection({ variable })}
              apply={apply}
            />
          </aside>
          <Splitter
            orientation="vertical"
            label="Resize the left panel"
            size={left}
            min={200}
            max={560}
            onSize={setLeft}
          />
          <section className="cn-anim-centre cn-animgraph-centre" aria-label="Graph">
            <Breadcrumbs file={path.slice(path.lastIndexOf("/") + 1)} open={open} onOpen={openScope} />
            {open.kind === "machine" ? (
              <MachineCanvas
                key={`machine:${open.machine}`}
                graph={graph}
                machine={open.machine}
                diagnostics={diagnostics}
                revision={revision}
                requests={requests}
                selected={machinePick}
                onSelect={setSelection}
                apply={apply}
                onAddState={addState}
                onRefused={setError}
                onOpenState={(state) => openScope({ kind: "state", machine: open.machine, state })}
              />
            ) : (
              <PoseCanvas
                key={open.kind === "state" ? `state:${open.machine}/${open.state}` : "graph"}
                graph={graph}
                diagnostics={diagnostics}
                view={pose}
                revision={revision}
                requests={requests}
                selected={selectedNode}
                onSelect={(node) => setSelection(node === undefined ? undefined : { node })}
                apply={apply}
                onAdd={addNode}
                onRefused={setError}
                onOpenMachine={(machine) => openScope({ kind: "machine", machine })}
              />
            )}
          </section>
          <Splitter
            orientation="vertical"
            label="Resize the right panel"
            size={right}
            min={200}
            max={560}
            onSize={setRight}
            grows={-1}
          />
          <aside className="cn-anim-pane cn-animgraph-right" style={{ width: right }} aria-label="Details">
            <div className="cn-animgraph-details">
              <PaneTabs tabs={["Details", "Preview Scene Settings"]}>
                {(tab) =>
                  tab === "Details" ? (
                    <Details
                      graph={graph}
                      loaded={loaded}
                      open={open}
                      selection={selection}
                      clips={clips}
                      apply={apply}
                      validate={validate}
                      onSelect={setSelection}
                      onOpen={openScope}
                    />
                  ) : (
                    <PreviewSettings
                      scene={scene}
                      onScene={(change) => setScene((s) => ({ ...s, ...change }))}
                      speed={speed}
                      onSpeed={setSpeed}
                    />
                  )
                }
              </PaneTabs>
            </div>
            <Splitter
              orientation="horizontal"
              label="Resize the Asset Browser"
              size={browserHeight}
              min={120}
              max={600}
              onSize={setBrowserHeight}
              grows={-1}
            />
            <section className="cn-animgraph-browser" style={{ height: browserHeight }} aria-label="Preview and assets">
              <PaneTabs tabs={["Anim Preview Editor", "Asset Browser"]}>
                {(tab) =>
                  tab === "Anim Preview Editor" ? (
                    <AnimPreviewEditor
                      graph={graph}
                      live={liveValues}
                      onLive={(name, value) => setLiveValues((v) => ({ ...v, [name]: value }))}
                      onFire={fire}
                      playing={playing}
                      onPlaying={setPlaying}
                      onRestart={restart}
                      apply={apply}
                      time={time}
                    />
                  ) : (
                    <AssetBrowser
                      session={session}
                      current=""
                      onPreview={() => undefined}
                      onOpen={(clip) =>
                        open.kind === "machine" ? addState(undefined, clip) : addNode("Clip", undefined, clip)
                      }
                      revision={revision}
                    />
                  )
                }
              </PaneTabs>
            </section>
          </aside>
        </div>
      </div>
    </LiveContext.Provider>
  );
}

/** The path to the open graph: file › AnimGraph › machine › state. */
function Breadcrumbs({ file, open, onOpen }: { file: string; open: Scope; onOpen: (scope: Scope) => void }) {
  const crumbs: { label: string; scope: Scope }[] = [{ label: ANIM_GRAPH, scope: TOP }];
  if (open.kind !== "graph") crumbs.push({ label: open.machine, scope: { kind: "machine", machine: open.machine } });
  if (open.kind === "state") crumbs.push({ label: open.state, scope: open });
  return (
    <nav aria-label="Breadcrumbs" className="cn-animgraph-crumbs">
      <button onClick={() => onOpen(TOP)}>{file}</button>
      {crumbs.map((c, i) => (
        <span key={c.label + String(i)} className="cn-animgraph-crumb">
          <span>›</span>
          <button aria-current={i === crumbs.length - 1 ? "page" : undefined} onClick={() => onOpen(c.scope)}>
            {c.label}
          </button>
        </span>
      ))}
    </nav>
  );
}

/** Details for what is selected: a node, a variable, a state or a transition. */
function Details(props: {
  graph: AnimGraph;
  loaded: Loaded;
  open: Scope;
  selection: Selection;
  clips: readonly string[];
  apply: (edits: AnimGraphEdit[]) => void;
  validate: (graph: AnimGraph) => Promise<AnimGraphDiagnostic[]>;
  onSelect: (selection: Selection) => void;
  onOpen: (scope: Scope) => void;
}) {
  const { graph, loaded, open, selection, clips, apply, validate, onSelect, onOpen } = props;
  if (selection === undefined) return <p className="cn-anim-hint">Select a node, a state or a variable.</p>;
  if ("node" in selection)
    return (
      <NodeDetails
        graph={graph}
        name={selection.node}
        nodeWidget={loaded.nodeWidget}
        clips={clips}
        apply={apply}
        onRenamed={(to) => onSelect({ node: to })}
      />
    );
  if ("variable" in selection)
    return (
      <VariableDetails
        graph={graph}
        name={selection.variable}
        apply={apply}
        onRenamed={(to) => onSelect({ variable: to })}
      />
    );
  if (open.kind !== "machine") return <p className="cn-anim-hint">Select a node, a state or a variable.</p>;
  const machine = open.machine;
  if ("state" in selection)
    return (
      <StateDetails
        graph={graph}
        machine={machine}
        state={selection.state}
        apply={apply}
        onRenamed={(to) => onSelect({ state: to })}
        onOpen={() => onOpen({ kind: "state", machine, state: selection.state })}
        onTransition={(transition) => onSelect({ transition })}
      />
    );
  return (
    <TransitionDetails
      graph={graph}
      machine={machine}
      index={selection.transition}
      widget={loaded.transitionWidget}
      apply={apply}
      validate={validate}
      onRemoved={() => onSelect(undefined)}
    />
  );
}
