// What a brain's steps do, in plain words (M23b 23b.1). Only wording lives here: what a step means
// is the engine's (`concordia-graph`'s library and `compile_behavior`).
import type { Literal } from "../api/generated/MethodGraphApplyParams";
import type { GraphJson, Input } from "../graph/model";

type Nodes = GraphJson["nodes"];
export type Inputs = Record<string, Input>;

/** A constant as text; floats without their f32 tail. */
export function literalText(value: Literal): string {
  const inner = Object.values(value)[0] as unknown;
  if (typeof inner === "number") return String(Number(inner.toFixed(4)));
  if (typeof inner === "boolean") return inner ? "yes" : "no";
  if (Array.isArray(inner)) return inner.map((n) => String(Number(Number(n).toFixed(4)))).join(", ");
  return String(inner);
}

/** The constant on `pin` as text, if it has one. */
export function constant(inputs: Inputs, pin: string): string | undefined {
  const input = inputs[pin];
  return input !== undefined && "Value" in input ? literalText(input.Value) : undefined;
}

/** `in_danger` → `in danger`; `group.target` → `the group's target`. */
export const plain = (name: string): string => name.replace(/^group\./, "the group's ").replaceAll(/[_.]/g, " ");
const upper = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);
/** `behavior.keep_distance` → `Keep distance`. */
export const opName = (op: string): string => upper(plain(op.slice(op.indexOf(".") + 1)));
const fileName = (path: string) => path.slice(path.lastIndexOf("/") + 1).replace(/\.(query|graph)\.ron$/, "");

const COMPARES: Record<string, string> = { eq: "is", ne: "is not", lt: "<", le: "≤", gt: ">", ge: "≥" };

/** `if in danger`, `if health < 0.3`, `if threat is set`. */
function condition(at: (pin: string) => string | undefined, key: (pin: string) => string): string {
  const [op, value, name] = [at("op") ?? "eq", at("value"), key("key")];
  if (op === "set") return `if ${name} is set`;
  if (op === "unset") return `if ${name} is not set`;
  const truth = value === "true" || value === "false";
  if (truth && (op === "eq" || op === "ne"))
    return (value === "true") === (op === "eq") ? `if ${name}` : `if not ${name}`;
  return `if ${name} ${COMPARES[op] ?? op} ${value ?? "?"}`;
}

/** What a step does; `undefined` for an op this editor has no words for. */
function phrase(op: string, inputs: Inputs): string | undefined {
  const at = (pin: string) => constant(inputs, pin);
  const is = (pin: string) => at(pin) ?? "?";
  const key = (pin: string) => (at(pin) === undefined ? "?" : plain(is(pin)));
  const seconds = (pin: string) => `${is(pin)} s`;
  const about = (pin: string, word: string) => (at(pin) === undefined ? "" : ` ${word} ${key(pin)}`);
  switch (op) {
    case "behavior.selector":
      return "Pick the first that works";
    case "behavior.sequence":
      return "Do each in order";
    case "behavior.parallel":
      return at("policy") === "one" ? "Do all at once, until one works" : "Do all at once";
    case "behavior.random":
      return at("weights") === undefined ? "Pick one at random" : `Pick one at random (${is("weights")})`;
    case "behavior.utility":
      return "Pick what scores best";
    case "behavior.condition":
      return condition(at, key);
    case "behavior.cooldown":
      return `rests ${seconds("seconds")} afterwards`;
    case "behavior.loop":
      return at("count") === undefined || at("count") === "0" ? "again and again" : `${is("count")} times`;
    case "behavior.time_limit":
      return `for up to ${seconds("seconds")}`;
    case "behavior.take_turn":
      return `on a ${plain(is("pool"))} turn at ${key("key")}`;
    case "behavior.take_place":
      return `with a place ${is("radius")} m around ${key("around")}`;
    case "behavior.inverter":
      return "works if this fails";
    case "behavior.move_to":
      return `${at("run") === "yes" ? "Run" : "Walk"} to ${key("key")}${at("follow") === "yes" ? ", keeping up" : ""}`;
    case "behavior.wait":
      return `Wait ${seconds("seconds")}`;
    case "behavior.play_anim":
      return `Play ${key("trigger")}`;
    case "behavior.face":
      return `Face ${key("key")}`;
    case "behavior.set_key":
      return at("value") === undefined ? `Forget ${key("key")}` : `Set ${key("key")} to ${is("value")}`;
    case "behavior.cast":
      return `Cast ${key("skill")} at ${key("target_key")}`;
    case "behavior.find_position":
      return `Find ${key("key")} with ${plain(fileName(is("query")))}`;
    case "behavior.call":
      return `Call out “${is("topic")}”${about("about_key", "about")}`;
    case "behavior.share":
      return `Tell the group ${key("key")}`;
    case "behavior.strafe":
      return `Circle ${key("key")} at ${is("radius")} m`;
    case "behavior.keep_distance":
      return `Stay ${is("min")}–${is("max")} m from ${key("key")}`;
    case "behavior.dodge":
      return "Get out of danger";
    case "behavior.flee":
      return `Flee ${key("key")}, ${is("distance")} m`;
    case "behavior.patrol":
      return `Patrol${about("route_key", "along")}`;
    case "behavior.wander":
      return `Wander ${is("radius")} m${about("around_key", "around")}`;
    case "behavior.investigate":
      return `Investigate ${key("key")}`;
    case "behavior.stay_near":
      return `Stay within ${is("distance")} m of ${key("key")}`;
    case "behavior.act":
      return `Do ${key("action")}${about("target_key", "to")}`;
    case "behavior.use_action":
      return `Use one of its actions on ${key("target_key")}`;
    case "behavior.run_graph":
      return `Run ${plain(fileName(is("graph")))}`;
    case "behavior.plan":
      return `Ask the game's AI: ${is("goal")}`;
    case "behavior.succeed":
      return "Succeed";
    case "behavior.fail":
      return "Fail";
    case "behavior.custom":
      return `Custom: ${key("name")}`;
    default:
      return undefined;
  }
}

/** What a node does, in plain words; an unknown op says its own name. */
export const wordsOf = (op: string, inputs: Inputs): string => phrase(op, inputs) ?? opName(op);

/** Values already said in words where they stand. */
const SAID = new Set(["behavior.condition"]);

/** A step's settings as rows (`Seconds`, `0.3`), except those a condition's words already give. */
export function settings(nodes: Nodes, op: string, inputs: Inputs): [string, string][] {
  const shown = Object.entries(inputs).filter(([pin]) => !SAID.has(op) || pin === "abort");
  return shown.map(([pin, input]) => [opName(`.${pin}`), valueText(nodes, input)]);
}

/** What feeds a pin: a constant, or the linked values written as a sum (`linear(health)`). */
export function valueText(nodes: Nodes, input: Input, depth = 0): string {
  if ("Value" in input) return literalText(input.Value);
  const node = nodes[input.Link[0]];
  // A broken graph may link in a circle.
  if (node === undefined || depth > 12) return "?";
  const variable = /^var\.get\.(.+)$/.exec(node.op)?.[1];
  if (variable !== undefined) return plain(variable);
  const parts = Object.entries(node.inputs).map(([pin, i]) => {
    const text = valueText(nodes, i, depth + 1);
    return "Value" in i ? `${plain(pin)} ${text}` : text;
  });
  return `${plain(node.op.slice(node.op.indexOf(".") + 1))}(${parts.join(", ")})`;
}
