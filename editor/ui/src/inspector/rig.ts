// Rig data for the Inspector (M12 12.13b): the engine's rig.validate, rig.evaluate, rig.read and
// rig.apply replies, checked at runtime, and controls grouped by the space each declares.
import type { MethodRigApplyResult } from "../api/generated/MethodRigApplyResult";
import type { RigEdit } from "../api/generated/MethodRigApplyParams";
import type { ControlSummary, RigDiagnostic, Space } from "../api/generated/MethodRigValidateResult";
import type { EditorSession } from "../engine/session";
import { EDITOR_ACTOR } from "../engine/session";

type Json = Record<string, unknown>;

export type { ControlSummary, RigDiagnostic, RigEdit, Space };

/** A rig file's model as the Inspector edits it: named controls, parameters and units. */
export interface RigModel {
  controls: Record<string, unknown>;
  params: Record<string, unknown>;
  units: Record<string, unknown>;
  forward: string[];
  setup: string[];
  backward: string[];
}

/** A group of controls that share a declared space. */
export interface ControlGroup {
  label: string;
  controls: ControlSummary[];
}

const isObject = (value: unknown): value is Json =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** Throws when an engine reply doesn't have the shape the Inspector relies on. */
function expect(ok: boolean, what: string): asserts ok {
  if (!ok) throw new Error(`unexpected engine reply: ${what}`);
}

function isSpace(value: unknown): value is Space {
  if (value === "World" || value === "Root") return true;
  if (!isObject(value)) return false;
  const keys = Object.keys(value);
  return keys.length === 1 && (keys[0] === "Bone" || keys[0] === "Control") && typeof value[keys[0]] === "string";
}

function isDiagnostic(value: unknown): value is RigDiagnostic {
  return isObject(value) && typeof value["message"] === "string" && typeof value["path"] === "string";
}

function diagnostics(value: unknown, what: string): RigDiagnostic[] {
  expect(Array.isArray(value) && value.every(isDiagnostic), `${what} diagnostics`);
  return value;
}

function names(value: unknown, what: string): string[] {
  const list = value ?? [];
  expect(Array.isArray(list) && list.every((n) => typeof n === "string"), what);
  return list;
}

function record(value: unknown, what: string): Record<string, unknown> {
  const map = value ?? {};
  expect(isObject(map), what);
  return map;
}

/** `rig.validate`'s controls, checked. */
export function parseControls(reply: unknown): ControlSummary[] {
  expect(isObject(reply) && Array.isArray(reply["controls"]), "rig.validate controls");
  const controls = reply["controls"] as unknown[];
  for (const c of controls) {
    expect(
      isObject(c) && typeof c["name"] === "string" && typeof c["value"] === "string" && isSpace(c["space"]),
      "rig.validate control",
    );
  }
  return controls as ControlSummary[];
}

/** `rig.evaluate`'s control values by name, checked. */
export function parseControlValues(reply: unknown): Record<string, unknown> {
  expect(isObject(reply), "rig.evaluate");
  return record(reply["controls"], "rig.evaluate controls");
}

/** `rig.read`'s rig (null when the file doesn't parse) and diagnostics, checked. */
export function parseRead(reply: unknown): { rig: RigModel | null; diagnostics: RigDiagnostic[] } {
  expect(isObject(reply), "rig.read");
  const rig = reply["rig"];
  const found = diagnostics(reply["diagnostics"], "rig.read");
  if (rig === null || rig === undefined) return { rig: null, diagnostics: found };
  expect(isObject(rig), "rig.read rig");
  return {
    rig: {
      controls: record(rig["controls"], "rig controls"),
      params: record(rig["params"], "rig params"),
      units: record(rig["units"], "rig units"),
      forward: names(rig["forward"], "rig forward"),
      setup: names(rig["setup"], "rig setup"),
      backward: names(rig["backward"], "rig backward"),
    },
    diagnostics: found,
  };
}

/** `rig.apply`'s result, checked. */
export function parseApply(reply: unknown): MethodRigApplyResult {
  expect(isObject(reply) && typeof reply["applied"] === "boolean" && typeof reply["ok"] === "boolean", "rig.apply");
  return { ...(reply as unknown as MethodRigApplyResult), diagnostics: diagnostics(reply["diagnostics"], "rig.apply") };
}

/** A space as a heading: "World", "Root", "Bone pelvis", "Control foot_l". */
export function spaceLabel(space: Space): string {
  if (typeof space === "string") return space;
  return "Bone" in space ? `Bone ${space.Bone}` : `Control ${space.Control}`;
}

/** `controls` grouped by declared space, groups in order of their first control. */
export function groupBySpace(controls: readonly ControlSummary[]): ControlGroup[] {
  const groups = new Map<string, ControlSummary[]>();
  for (const control of controls) {
    const label = spaceLabel(control.space);
    groups.set(label, [...(groups.get(label) ?? []), control]);
  }
  return [...groups].map(([label, members]) => ({ label, controls: members }));
}

/** Applies `edits` to the rig file at `path` as the editor's human (one undo step). */
export async function applyRig(session: EditorSession, path: string, edits: RigEdit[]): Promise<MethodRigApplyResult> {
  return parseApply(await session.call("rig.apply", { path, edits, actor: EDITOR_ACTOR }));
}
