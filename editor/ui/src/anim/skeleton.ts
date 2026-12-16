// The Skeleton Tree's model (M20 20.5): a model's bones as a tree in joint order (the Outliner's
// `buildTree` with bones for rows), filtered by search and by Unreal's bone filters, and picking a
// bone from where the viewport drew each joint.
import type { JointPoint } from "../api/generated/MethodAnimRenderResult";
import type { MethodAnimSkeletonResult, SkeletonBone } from "../api/generated/MethodAnimSkeletonResult";
import { type FlatRow, flatten } from "../outliner/rows";
import { buildTree, type EntityRow, type TreeNode } from "../outliner/tree";

export type Skeleton = MethodAnimSkeletonResult;
export type { SkeletonBone };

/** Which bones the tree lists (the gear menu). */
export type BoneFilter = "all" | "animated" | "none";

export const BONE_FILTERS: readonly [BoneFilter, string][] = [
  ["all", "Show All Bones"],
  ["animated", "Show Animated Bones"],
  ["none", "Hide Bones"],
];

/** The bones as display rows: matching `search` (and their ancestors), under `filter`. */
export function skeletonRows(
  bones: readonly SkeletonBone[],
  filter: BoneFilter,
  search: string,
  animated: ReadonlySet<string>,
): FlatRow[] {
  if (filter === "none") return [];
  const index = new Map(bones.map((b, i) => [b.name, i]));
  const rows: EntityRow[] = bones.map((b) => ({
    id: b.name,
    components: { Name: b.name, ...(typeof b.parent === "number" ? { Parent: bones[b.parent]?.name } : {}) },
  }));
  const byJoint = (a: TreeNode, b: TreeNode) => (index.get(a.id) ?? 0) - (index.get(b.id) ?? 0);
  const all = flatten(buildTree(rows, byJoint));
  const needle = search.trim().toLowerCase();
  const wanted = (name: string) =>
    (needle === "" || name.toLowerCase().includes(needle)) && (filter === "all" || animated.has(name));
  if (needle === "" && filter === "all") return all;
  const keep = new Set<string>();
  for (const b of bones) {
    if (!wanted(b.name)) continue;
    // A match keeps its ancestors, so it shows where it hangs.
    for (let at: SkeletonBone | undefined = b; at !== undefined && !keep.has(at.name);) {
      keep.add(at.name);
      at = typeof at.parent === "number" ? bones[at.parent] : undefined;
    }
  }
  return all.filter((r) => keep.has(r.node.id));
}

/** The joint drawn nearest (`x`, `y`) in image pixels, within `radius`. */
export function pickJoint(joints: readonly JointPoint[], x: number, y: number, radius = 12): string | undefined {
  let best: string | undefined;
  let bestD = radius * radius;
  for (const j of joints) {
    const d = (j.x - x) ** 2 + (j.y - y) ** 2;
    if (d <= bestD) {
      best = j.name;
      bestD = d;
    }
  }
  return best;
}

/** Where a click at (`cx`, `cy`) in a `box` lands in an image of `width`×`height` drawn with
 * `object-fit: contain`; undefined outside the image. */
export function imagePoint(
  box: { left: number; top: number; width: number; height: number },
  width: number,
  height: number,
  cx: number,
  cy: number,
): { x: number; y: number } | undefined {
  if (!(width > 0 && height > 0 && box.width > 0 && box.height > 0)) return undefined;
  const scale = Math.min(box.width / width, box.height / height);
  const left = box.left + (box.width - width * scale) / 2;
  const top = box.top + (box.height - height * scale) / 2;
  const x = (cx - left) / scale;
  const y = (cy - top) / scale;
  return x < 0 || y < 0 || x > width || y > height ? undefined : { x, y };
}
