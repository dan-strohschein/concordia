"""Independent float64 CCD (Wang and Chen 1991; Lander 1998), written from the papers, for
`ik::ccd_folded_onto_its_root_is_a_fixed_point_reported_degenerate` (M12 12.15).

A straight chain (0,0,0) -> (0,1,0) -> (0,2,0) aimed at (0,-1,0): the mid joint's first step is a
half turn that folds the tip onto the root. From there the root's step is undefined (the tip sits
on its pivot, and turning about the pivot can't move it), and the mid joint already points the tip
at the target, so every later step is the identity: a fixed point of CCD, 1 m from the target.
Run: python3 ccd_folded.py
"""
import math


def sub(a, b):
    return [a[i] - b[i] for i in range(3)]


def norm(a):
    return math.sqrt(sum(x * x for x in a))


def rotate(v, axis, angle):
    """Rodrigues' rotation of v about unit axis by angle."""
    c, s = math.cos(angle), math.sin(angle)
    k = axis
    cross = [k[1] * v[2] - k[2] * v[1], k[2] * v[0] - k[0] * v[2], k[0] * v[1] - k[1] * v[0]]
    dot = sum(k[i] * v[i] for i in range(3))
    return [v[i] * c + cross[i] * s + k[i] * dot * (1 - c) for i in range(3)]


def step(chain, j, target):
    """Turns joint j so the tip points at the target; False when undefined."""
    pivot = chain[j]
    to_tip, to_target = sub(chain[-1], pivot), sub(target, pivot)
    if norm(to_tip) < 1e-12 or norm(to_target) < 1e-12:
        return False
    a = [x / norm(to_tip) for x in to_tip]
    b = [x / norm(to_target) for x in to_target]
    cross = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    angle = math.atan2(norm(cross), sum(a[i] * b[i] for i in range(3)))
    if norm(cross) < 1e-12:
        if angle < 1e-12:
            return True
        # Antiparallel: any axis perpendicular to a.
        other = [1.0, 0.0, 0.0] if abs(a[0]) < 0.9 else [0.0, 1.0, 0.0]
        axis = [a[1] * other[2] - a[2] * other[1], a[2] * other[0] - a[0] * other[2],
                a[0] * other[1] - a[1] * other[0]]
    else:
        axis = cross
    axis = [x / norm(axis) for x in axis]
    for k in range(j + 1, len(chain)):
        chain[k] = [pivot[i] + r for i, r in enumerate(rotate(sub(chain[k], pivot), axis, angle))]
    return True


chain = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 2.0, 0.0]]
target = [0.0, -1.0, 0.0]
degenerate = False
for _ in range(64):
    for j in reversed(range(len(chain) - 1)):
        degenerate |= not step(chain, j, target)
print("tip", [round(x, 12) for x in chain[-1]], "error", norm(sub(chain[-1], target)),
      "degenerate", degenerate)
