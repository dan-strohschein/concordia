// The Animation Blueprint's live preview (M20 20.14, ADR-0422): what each `animgraph.preview` call
// asks for besides the camera (variable values, triggers fired since the last call, the seconds
// since it, a fresh start), and the report it returns, shared with the cards and wires that draw
// it (weights, the active state, a cross-fade's progress).
import { createContext } from "react";

import type { NodeReport } from "../api/generated/MethodAnimgraphPreviewResult";
import { type AnimGraph, type AnimGraphEdit, type Parameter, parameterKind } from "./graphModel";

/** The most seconds one call advances: a stall (a hidden tab, a slow frame) doesn't jump the preview. */
export const MAX_STEP = 0.25;

/** Preview values set in the Anim Preview Editor, by variable (not saved until Apply to Defaults). */
export type LiveValues = Record<string, number | boolean>;

/** Time, triggers and restarts between preview calls; taken as each call is sent. */
export class LivePlayer {
  private last: number | undefined;
  private fires: string[] = [];
  private restartNext = true;

  constructor(private readonly now: () => number = () => performance.now()) {}

  /** Fires a trigger on the next call. */
  fire(name: string): void {
    this.fires.push(name);
  }

  /** Starts the graph over on the next call (defaults, the start state, time 0). */
  restart(): void {
    this.restartNext = true;
    this.fires = [];
    this.last = undefined;
  }

  /**
   * What the call being sent asks for: the seconds since the last call (× `speed`; 0 while paused,
   * and on the first call after a pause), the triggers fired since, and whether to start over.
   */
  take(playing: boolean, speed: number): { advance: number; fire: string[]; reset: boolean } {
    const t = this.now();
    const since = this.last === undefined ? 0 : ((t - this.last) / 1000) * speed;
    const advance = playing ? Math.min(Math.max(since, 0), MAX_STEP) : 0;
    this.last = playing ? t : undefined;
    const out = { advance, fire: this.fires, reset: this.restartNext };
    this.fires = [];
    this.restartNext = false;
    return out;
  }
}

/** A variable's value as a preview sees it: its live value if it has one of its kind, else its default. */
export function valueOf(p: Parameter, live: number | boolean | undefined): number | boolean | undefined {
  const kind = parameterKind(p);
  if (kind === "Trigger") return undefined;
  if (kind === "Bool") return typeof live === "boolean" ? live : (p as { Bool: boolean }).Bool;
  const fallback = kind === "Float" ? (p as { Float: number }).Float : (p as { Int: number }).Int;
  if (typeof live !== "number" || !Number.isFinite(live)) return fallback;
  return kind === "Int" ? Math.round(live) : live;
}

/** `animgraph.preview`'s `floats`, `ints` and `bools`: every declared variable's value. */
export function inputsOf(graph: AnimGraph, live: LiveValues) {
  const floats: Record<string, number> = {};
  const ints: Record<string, number> = {};
  const bools: Record<string, boolean> = {};
  for (const [name, p] of Object.entries(graph.parameters)) {
    const v = valueOf(p, live[name]);
    const kind = parameterKind(p);
    if (kind === "Float") floats[name] = v as number;
    if (kind === "Int") ints[name] = v as number;
    if (kind === "Bool") bools[name] = v as boolean;
  }
  return { floats, ints, bools };
}

/** Apply to Defaults: a `SetParameter` for each variable whose live value differs from its default. */
export function defaultsEdits(graph: AnimGraph, live: LiveValues): AnimGraphEdit[] {
  return Object.entries(graph.parameters).flatMap(([name, p]): AnimGraphEdit[] => {
    const kind = parameterKind(p);
    const v = valueOf(p, live[name]);
    if (kind === "Trigger" || v === valueOf(p, undefined)) return [];
    const value: Parameter =
      kind === "Bool" ? { Bool: v as boolean } : kind === "Int" ? { Int: v as number } : { Float: v as number };
    return [{ SetParameter: { name, value } }];
  });
}

/** What the cards and wires draw from the last preview: node weights and each node's report. */
export interface Live {
  weights: Record<string, number>;
  nodes: Record<string, NodeReport>;
}

export const LiveContext = createContext<Live | undefined>(undefined);

/** The last report, as the cards read it (a result without one reads as nothing playing). */
export function liveOf(result: { weights?: Record<string, number>; report?: { nodes?: NodeReport[] } }): Live {
  const nodes = Array.isArray(result.report?.nodes) ? result.report.nodes : [];
  return { weights: result.weights ?? {}, nodes: Object.fromEntries(nodes.map((n) => [n.name, n])) };
}

/** A wire's width for its node's weight (0..1): thin when idle, thick at full weight. */
export const wireWidth = (weight: number | undefined): number =>
  weight === undefined ? 2 : 1.25 + 4.75 * Math.min(Math.max(weight, 0), 1);
