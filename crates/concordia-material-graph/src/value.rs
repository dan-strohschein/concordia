//! Values flowing along a shader graph: float vectors of width 1–4. A scalar meeting a wider
//! vector splats; narrower components read as zero.

/// A float vector of `width` components (the rest are zero).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Value {
    /// Components.
    pub c: [f32; 4],
    /// How many are used (1–4).
    pub width: u8,
}

impl Value {
    /// `x` in every component of a `width`-wide value.
    pub fn splat(x: f32, width: u8) -> Self {
        debug_assert!((1..=4).contains(&width));
        let mut c = [0.0; 4];
        c[..usize::from(width)].fill(x);
        Self { c, width }
    }

    /// A scalar.
    pub fn scalar(x: f32) -> Self {
        Self::splat(x, 1)
    }

    /// The first `width` of `c`.
    pub fn of(c: [f32; 4], width: u8) -> Self {
        debug_assert!((1..=4).contains(&width));
        let mut out = [0.0; 4];
        out[..usize::from(width)].copy_from_slice(&c[..usize::from(width)]);
        Self { c: out, width }
    }

    /// Component `i` as an operand: a scalar splats, missing components are zero.
    pub fn at(&self, i: usize) -> f32 {
        match self.width {
            1 => self.c[0],
            w if i < usize::from(w) => self.c[i],
            _ => 0.0,
        }
    }

    /// The first component.
    pub fn x(&self) -> f32 {
        self.c[0]
    }

    /// The first three components as a point (a scalar or a 2D value padded with zeros).
    pub fn point(&self) -> [f32; 3] {
        let pad = |i: usize| {
            if i < usize::from(self.width) {
                self.c[i]
            } else {
                0.0
            }
        };
        [pad(0), pad(1), pad(2)]
    }

    /// `f` on each of `width` components.
    pub fn map(&self, width: u8, f: impl Fn(f32) -> f32) -> Self {
        Self::build(width, |i| f(self.at(i)))
    }

    /// `f` on matching components of `a` and `b`.
    pub fn zip(a: &Self, b: &Self, width: u8, f: impl Fn(f32, f32) -> f32) -> Self {
        Self::build(width, |i| f(a.at(i), b.at(i)))
    }

    /// `f` on matching components of three values.
    pub fn zip3(a: &Self, b: &Self, c: &Self, width: u8, f: impl Fn(f32, f32, f32) -> f32) -> Self {
        Self::build(width, |i| f(a.at(i), b.at(i), c.at(i)))
    }

    /// A value from a component function.
    pub fn build(width: u8, f: impl Fn(usize) -> f32) -> Self {
        let mut c = [0.0; 4];
        for (i, slot) in c.iter_mut().enumerate().take(usize::from(width)) {
            *slot = f(i);
        }
        Self { c, width }
    }
}
