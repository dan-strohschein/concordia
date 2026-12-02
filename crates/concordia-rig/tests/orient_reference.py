#!/usr/bin/env python3
"""Independent reference for `swing_twist_limit_matches_reference_decomposition` (tests/orient.rs).

Pure Python, float64, no dependencies. Run `python3 orient_reference.py` and paste its output
into the `REFERENCE` table of tests/orient.rs.

It derives the swing differently from the Rust code (Dobrowolski's projection, arXiv:1506.05481):
the swing is the shortest arc taking the twist axis `a` to `q a` (the twist leaves `a` fixed, so
`q a = swing a`, and a swing's axis is perpendicular to `a`), and the twist is `swing^-1 q`.
The limit keeps each part's axis and clamps its angle: swing to [0, swing_deg], twist to
[-twist_deg, twist_deg]; the result is `swing' twist'`. Quaternions are (x, y, z, w).
"""
import math


def norm(v):
    n = math.sqrt(sum(c * c for c in v))
    return tuple(c / n for c in v)


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def axis_angle(axis, deg):
    ax = norm(axis)
    h = math.radians(deg) / 2.0
    s = math.sin(h)
    return (ax[0] * s, ax[1] * s, ax[2] * s, math.cos(h))


def mul(p, q):
    px, py, pz, pw = p
    qx, qy, qz, qw = q
    return (
        pw * qx + px * qw + py * qz - pz * qy,
        pw * qy - px * qz + py * qw + pz * qx,
        pw * qz + px * qy - py * qx + pz * qw,
        pw * qw - px * qx - py * qy - pz * qz,
    )


def conj(q):
    return (-q[0], -q[1], -q[2], q[3])


def rotate(q, v):
    r = mul(mul(q, (v[0], v[1], v[2], 0.0)), conj(q))
    return r[:3]


def canonical(q):
    return q if q[3] >= 0.0 else tuple(-c for c in q)


def arc(a, b):
    """Shortest rotation taking unit `a` to unit `b` (not antiparallel)."""
    c = cross(a, b)
    q = (c[0], c[1], c[2], 1.0 + dot(a, b))
    return norm(q)


def decompose(q, axis):
    a = norm(axis)
    q = canonical(q)
    swing = arc(a, norm(rotate(q, a)))
    twist = canonical(mul(conj(swing), q))
    return swing, twist


def angle_of(q):
    """Angle in [0, pi] of a canonical quaternion, and its unit axis (None at identity)."""
    s = math.sqrt(q[0] ** 2 + q[1] ** 2 + q[2] ** 2)
    if s < 1e-15:
        return 0.0, None
    return 2.0 * math.atan2(s, q[3]), (q[0] / s, q[1] / s, q[2] / s)


def limit(q, axis, swing_deg, twist_deg):
    a = norm(axis)
    swing, twist = decompose(q, a)
    sw_angle, sw_axis = angle_of(swing)
    if sw_axis is not None and sw_angle > math.radians(swing_deg):
        swing = axis_angle(sw_axis, swing_deg)
    tw_angle, tw_axis = angle_of(twist)
    if tw_axis is not None:
        signed = tw_angle if dot(tw_axis, a) >= 0.0 else -tw_angle
        clamped = max(-math.radians(twist_deg), min(math.radians(twist_deg), signed))
        twist = axis_angle(a, math.degrees(clamped))
    return canonical(mul(swing, twist))


CASES = [
    ("pure_twist_clamped", axis_angle((0, 1, 0), 50), (0, 1, 0), 30, 40),
    ("pure_swing_clamped", axis_angle((1, 0, 0), 70), (0, 1, 0), 45, 30),
    ("compound_both_clamped", axis_angle((1, 2, 3), 100), (0, 1, 0), 60, 20),
    ("oblique_axis", axis_angle((-0.3, 0.8, 0.5), 160), (1, 1, 0), 90, 90),
    ("inside_the_limits", axis_angle((0.2, 0.1, -0.9), 25), (0, 0, 1), 45, 45),
    ("negative_twist", mul(axis_angle((0, 0, 1), 30), axis_angle((1, 0, 0), -80)), (1, 0, 0), 20, 45),
]


def fmt(v):
    return "[" + ", ".join(f"{c:.9f}" for c in v) + "]"


def main():
    for name, q, axis, swing_deg, twist_deg in CASES:
        q = canonical(q)
        swing, twist = decompose(q, axis)
        limited = limit(q, axis, swing_deg, twist_deg)
        print("    Reference {")
        print(f'        name: "{name}",')
        print(f"        q: {fmt(q)},")
        print(f"        axis: {fmt(norm(axis))},")
        print(f"        swing_deg: {swing_deg:.1f},")
        print(f"        twist_deg: {twist_deg:.1f},")
        print(f"        swing: {fmt(swing)},")
        print(f"        twist: {fmt(twist)},")
        print(f"        limited: {fmt(limited)},")
        print("    },")


if __name__ == "__main__":
    main()
