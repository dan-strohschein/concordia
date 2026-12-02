#!/usr/bin/env python3
"""Independent reference for `two_bone_matches_analytic_reference_values` (M12 12.3, ADR-0261).

Places the mid joint by intersecting two spheres (radius l1 about the root, l2 about the solved
tip) rather than by the law of cosines the Rust solver uses, then measures the angles with atan2.
Run `python3 two_bone.py > two_bone.json` from this folder; stdlib only.
"""

import json
import math


def sub(a, b):
    return [a[i] - b[i] for i in range(3)]


def add(a, b):
    return [a[i] + b[i] for i in range(3)]


def scale(a, s):
    return [x * s for x in a]


def dot(a, b):
    return sum(a[i] * b[i] for i in range(3))


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def norm(a):
    return math.sqrt(dot(a, a))


def unit(a):
    return scale(a, 1.0 / norm(a))


def angle(a, b):
    """Angle between two vectors in degrees, by atan2 (not acos)."""
    return math.degrees(math.atan2(norm(cross(a, b)), dot(a, b)))


def solve(case):
    root, mid, tip = case["root"], case["mid"], case["tip"]
    target, pole = case["target"], case["pole"]
    l1, l2 = norm(sub(mid, root)), norm(sub(tip, mid))
    to_target = sub(target, root)
    distance = norm(to_target)
    axis = unit(to_target)
    reach = min(max(distance, abs(l1 - l2)), l1 + l2)
    tip_out = add(root, scale(axis, reach))
    # Sphere-sphere intersection: the circle's centre along the axis and its radius.
    along = (reach * reach + l1 * l1 - l2 * l2) / (2.0 * reach)
    radius = math.sqrt(max(l1 * l1 - along * along, 0.0))
    to_pole = sub(pole, root)
    bend = unit(sub(to_pole, scale(axis, dot(to_pole, axis))))
    mid_out = add(add(root, scale(axis, along)), scale(bend, radius))
    return {
        "mid": mid_out,
        "tip": tip_out,
        "knee_deg": angle(sub(root, mid_out), sub(tip_out, mid_out)),
        "root_deg": angle(sub(mid_out, root), axis),
        "reach_error": norm(sub(tip_out, target)),
    }


CASES = [
    {"name": "right_angle", "root": [0, 0, 0], "mid": [0, 0.5, 0], "tip": [0, 1, 0],
     "target": [0.5, 0.5, 0], "pole": [0, 0, 1]},
    {"name": "leg_forward_knee", "root": [0, 1, 0], "mid": [0, 0.55, 0.02], "tip": [0, 0.1, 0],
     "target": [0.1, 0.3, 0.2], "pole": [0, 0.6, 2]},
    {"name": "arm_unequal_bones", "root": [0.2, 1.4, 0], "mid": [0.5, 1.4, 0], "tip": [0.75, 1.4, 0],
     "target": [0.5, 1.2, 0.3], "pole": [0.4, 1.0, -1]},
    {"name": "beyond_reach", "root": [0, 0, 0], "mid": [1, 0, 0], "tip": [2, 0, 0],
     "target": [0, 3, 4], "pole": [1, 0, 0]},
    {"name": "inside_inner_radius", "root": [0, 0, 0], "mid": [2, 0, 0], "tip": [2, 1, 0],
     "target": [0.3, 0.2, 0.1], "pole": [0, 0, 5]},
    {"name": "oblique_pole", "root": [1, 2, 3], "mid": [1.4, 2.6, 3.1], "tip": [1.9, 2.9, 3.3],
     "target": [2.0, 2.0, 3.8], "pole": [3, 4, 2]},
    {"name": "nearly_straight", "root": [0, 0, 0], "mid": [0, 0, 1], "tip": [0, 0, 2],
     "target": [0.01, 0, 1.99], "pole": [1, 0, 1]},
    {"name": "tight_fold", "root": [0, 0, 0], "mid": [0, 1, 0], "tip": [0, 2, 0],
     "target": [0.1, 0.05, 0], "pole": [-1, 0, 0]},
]


def main():
    out = []
    for case in CASES:
        out.append({**case, "expected": solve(case)})
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
