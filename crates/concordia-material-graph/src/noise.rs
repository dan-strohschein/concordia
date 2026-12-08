//! Procedural noise, the CPU twin of `shaders/shader_lib.slang`: integer hashing (Wellons's
//! "lowbias32"), value noise, Perlin's improved gradient noise (2002), fBm, and Worley's cellular
//! noise (1996). Integer hashing keeps the CPU and the GPU on the same lattice.

/// A 32-bit integer hash ("lowbias32", public domain).
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// The hash of a lattice cell.
pub fn hash3(i: [i32; 3]) -> u32 {
    let h = hash(i[2] as u32);
    let h = hash((i[1] as u32).wrapping_add(h));
    hash((i[0] as u32).wrapping_add(h))
}

/// An object's stable random number in [0, 1) from its 128-bit id (the `input.object_random`
/// node; the renderer writes it into each instance).
pub fn object_random(id: u128) -> f32 {
    let words = [0, 32, 64, 96].map(|s| (id >> s) as u32);
    unit(words.iter().fold(0x2545_f491, |h, w| hash(h ^ w)))
}

/// A hash as a float in [0, 1).
pub fn unit(h: u32) -> f32 {
    (h >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Perlin's quintic fade, 6t⁵ − 15t⁴ + 10t³.
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The lattice cell of `p` and the position inside it.
fn cell(p: [f32; 3]) -> ([i32; 3], [f32; 3]) {
    let f = p.map(f32::floor);
    (f.map(|x| x as i32), [p[0] - f[0], p[1] - f[1], p[2] - f[2]])
}

/// Trilinear blend of a corner function over the cell of `p`.
fn blend(p: [f32; 3], corner: impl Fn([i32; 3], [f32; 3]) -> f32) -> f32 {
    let (i, f) = cell(p);
    let at = |dx: i32, dy: i32, dz: i32| {
        let d = [f[0] - dx as f32, f[1] - dy as f32, f[2] - dz as f32];
        corner([i[0] + dx, i[1] + dy, i[2] + dz], d)
    };
    let [u, v, w] = f.map(fade);
    let x00 = lerp(at(0, 0, 0), at(1, 0, 0), u);
    let x10 = lerp(at(0, 1, 0), at(1, 1, 0), u);
    let x01 = lerp(at(0, 0, 1), at(1, 0, 1), u);
    let x11 = lerp(at(0, 1, 1), at(1, 1, 1), u);
    lerp(lerp(x00, x10, v), lerp(x01, x11, v), w)
}

/// Value noise in [0, 1).
pub fn value_noise(p: [f32; 3]) -> f32 {
    blend(p, |c, _| unit(hash3(c)))
}

/// Perlin's gradient of `h` (one of twelve edge directions) dotted with `d`.
fn grad(h: u32, d: [f32; 3]) -> f32 {
    let h = h & 15;
    let u = if h < 8 { d[0] } else { d[1] };
    let v = if h < 4 {
        d[1]
    } else if h == 12 || h == 14 {
        d[0]
    } else {
        d[2]
    };
    let u = if h & 1 == 0 { u } else { -u };
    let v = if h & 2 == 0 { v } else { -v };
    u + v
}

/// Gradient noise, signed (about −1..1).
pub fn gradient_signed(p: [f32; 3]) -> f32 {
    blend(p, |c, d| grad(hash3(c), d))
}

/// Gradient noise in about 0..1.
pub fn gradient_noise(p: [f32; 3]) -> f32 {
    0.5 + 0.5 * gradient_signed(p)
}

/// Fractal Brownian motion of gradient noise: 1–8 octaves, normalized to about 0..1.
pub fn fbm(p: [f32; 3], octaves: f32, lacunarity: f32, gain: f32) -> f32 {
    let n = octaves.floor().clamp(1.0, 8.0) as u32;
    let (mut sum, mut norm, mut amp, mut freq) = (0.0, 0.0, 1.0, 1.0);
    for _ in 0..n {
        sum += amp * gradient_signed(p.map(|x| x * freq));
        norm += amp;
        amp *= gain;
        freq *= lacunarity;
    }
    if norm == 0.0 {
        0.5
    } else {
        0.5 + 0.5 * sum / norm
    }
}

/// Cellular noise: (distance to the nearest feature point, that cell's random id in 0..1).
pub fn voronoi(p: [f32; 3], jitter: f32) -> [f32; 2] {
    let (i, _) = cell(p);
    let mut best = (f32::MAX, 0.0);
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let c = [i[0] + dx, i[1] + dy, i[2] + dz];
                let h0 = hash3(c);
                let (h1, h2) = (hash(h0), hash(hash(h0)));
                let point = [
                    c[0] as f32 + jitter * unit(h0),
                    c[1] as f32 + jitter * unit(h1),
                    c[2] as f32 + jitter * unit(h2),
                ];
                let d = [p[0] - point[0], p[1] - point[1], p[2] - point[2]];
                let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                if dist < best.0 {
                    best = (dist, unit(hash(h2)));
                }
            }
        }
    }
    [best.0, best.1]
}

/// A 3D checkerboard: 0 or 1 by the parity of the cell.
pub fn checker(p: [f32; 3]) -> f32 {
    let s = p[0].floor() + p[1].floor() + p[2].floor();
    s - 2.0 * (s * 0.5).floor()
}
