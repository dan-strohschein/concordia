// The garment paint brush in the viewport. The engine does the work: `viewport.pointer_ray` turns the
// pointer into a ray, `cloth.brush` finds the garment under it and draws the tint and ring, and
// `cloth.paint` paints around each hit. The page forwards the latest pointer (one call in flight)
// and wraps a stroke in one transaction, so one stroke is one undo.
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import type { Vec3 } from "../viewport/camera";
import type { Pointer, PointerTool } from "../viewport/pointer";
import { parseLegend, type Falloff, type Legend, type MapName, type Mode } from "./brush";

/** What the brush paints with. */
export interface BrushSettings {
  /** The wearer. */
  entity: string;
  map: MapName;
  mode: Mode;
  value: number;
  radius: number;
  falloff: Falloff;
  mirror: boolean;
}

/** What the tint depends on. */
export type Tint = Pick<BrushSettings, "entity" | "map" | "radius" | "mirror">;

/** The settings a brush starts with, before the panel's. */
const DEFAULTS: Omit<BrushSettings, keyof Tint> = { mode: "Paint", value: 0, falloff: "Smooth" };

interface Ray {
  origin: Vec3;
  direction: Vec3;
}

interface BrushHit {
  hit: Vec3 | null;
  legend: unknown;
}

const isVec3 = (v: unknown): v is Vec3 =>
  Array.isArray(v) && v.length === 3 && v.every((c) => typeof c === "number" && Number.isFinite(c));

export class PaintBrush implements PointerTool {
  private settings: BrushSettings | undefined;
  private latest: Pointer | undefined;
  private busy: Promise<void> | undefined;
  private stroke: { txn: Promise<string | undefined>; dabs: number } | undefined;
  /** The last pointer ray, so a refresh keeps the ring where it was. */
  private ray: Ray | undefined;

  constructor(private readonly session: EditorSession) {}

  /** Paints with `settings` from the next dab on. */
  update(settings: BrushSettings): void {
    this.settings = settings;
  }

  /** Shows a garment tinted by its map (no ring until the pointer moves); resolves its legend. */
  async show(tint: Tint & Partial<BrushSettings>): Promise<Legend | undefined> {
    const settings = { ...DEFAULTS, ...this.settings, ...tint };
    this.settings = settings;
    this.ray = undefined;
    const r = await this.session.call<BrushHit>("cloth.brush", this.brushParams(settings));
    return parseLegend(r.legend);
  }

  /** Redraws the tint after an edit (an undo, an agent's change), keeping the ring; not mid-stroke. */
  async refresh(): Promise<void> {
    const settings = this.settings;
    if (settings === undefined || this.stroke !== undefined) return;
    await this.session.call("cloth.brush", { ...this.brushParams(settings), ...this.ray });
  }

  /** Stops showing the garment. */
  async off(): Promise<void> {
    this.settings = undefined;
    await this.session.call("cloth.brush", {});
  }

  /** The pointer moved: the ring follows it, and a stroke in progress paints there. */
  move(p: Pointer): Promise<void> {
    this.latest = p;
    this.flush();
    return this.idle();
  }

  /** A press starts a stroke: one transaction until `up`. */
  down(p: Pointer): Promise<void> {
    const settings = this.settings;
    if (settings === undefined || this.stroke !== undefined) return Promise.resolve();
    const txn = this.session
      .call<{ txn: string }>("txn.begin", { label: `paint ${settings.map}`, actor: EDITOR_ACTOR })
      .then(
        (r) => r.txn,
        () => undefined,
      );
    this.stroke = { txn, dabs: 0 };
    return this.move(p);
  }

  /** Release: waits for the last dab, then commits the stroke (or drops it when nothing was painted). */
  async up(): Promise<void> {
    const stroke = this.stroke;
    if (stroke === undefined) return;
    await this.idle();
    this.stroke = undefined;
    const txn = await stroke.txn;
    if (txn === undefined) return;
    await this.session.call(stroke.dabs > 0 ? "txn.commit" : "txn.abort", { txn, actor: EDITOR_ACTOR });
  }

  /** Resolves once no pointer is waiting or in flight. */
  async idle(): Promise<void> {
    while (this.busy !== undefined) await this.busy;
  }

  private flush(): void {
    const p = this.latest;
    if (this.busy !== undefined || p === undefined) return;
    this.latest = undefined;
    this.busy = this.aim(p)
      .catch((e: unknown) => console.warn("brush", e))
      .finally(() => {
        this.busy = undefined;
        this.flush();
      });
  }

  /** Casts `p`'s ray, moves the ring, and paints at the hit during a stroke. */
  private async aim(p: Pointer): Promise<void> {
    const settings = this.settings;
    if (settings === undefined) return;
    const ray = await this.session.call<Ray>("viewport.pointer_ray", { ...p });
    this.ray = ray;
    const r = await this.session.call<BrushHit>("cloth.brush", { ...this.brushParams(settings), ...ray });
    const stroke = this.stroke;
    if (stroke === undefined || !isVec3(r.hit)) return;
    stroke.dabs += 1;
    await this.session.call("cloth.paint", { ...this.paintParams(settings), at: [r.hit] });
  }

  private brushParams(s: BrushSettings): Record<string, unknown> {
    return { entity: s.entity, map: s.map, radius: s.radius, mirror: s.mirror };
  }

  private paintParams(s: BrushSettings): Record<string, unknown> {
    return {
      entity: s.entity,
      map: s.map,
      mode: s.mode,
      value: s.value,
      radius: s.radius,
      falloff: s.falloff,
      mirror: s.mirror,
      actor: EDITOR_ACTOR,
    };
  }
}
