//! Motion blur (M16 16.5, ADR-0344): the settings on the `Camera` and the CPU reference of the tile
//! passes `motion_blur.slang` must match (tested).
//!
//! McGuire, Hennessy, Bukowski and Osman, *A Reconstruction Filter for Plausible Motion Blur* (I3D
//! 2012): each output pixel's blur is a radius vector, half its motion over the shutter, in output
//! pixels. `tile_max` keeps each [`TILE`]-pixel tile's longest vector, `neighbour_max` the longest
//! over the tiles a radius can reach (clamped to the longest blur allowed), and `reconstruct`
//! gathers along it with depth-aware weights.

use std::num::NonZeroU32;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A tile's side in output pixels.
pub const TILE: u32 = 20;
/// Gather taps on each side of a pixel.
pub const SIDE_TAPS: u32 = 7;
/// Depths closer than this fraction of the nearer one are the same surface.
const SOFT_Z: f32 = 0.05;
/// Depth for the sky and anything past it.
const FAR_Z: f32 = 1e6;
/// The lowest `target_fps`.
const MIN_TARGET_FPS: f32 = 1.0;
/// The highest `target_fps`.
const MAX_TARGET_FPS: f32 = 1000.0;

/// Motion blur on a camera (off while `amount` is 0, the default until M16's gate).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct MotionBlur {
    /// The shutter as a fraction of the frame (Unreal's Amount): 0 off, 0.5 a 180° shutter.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub amount: f32,
    /// The longest blur as a fraction of the screen width (Unreal's Max).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub max: f32,
    /// The frame rate the shutter is relative to (Unreal's Target FPS); none: the real one.
    pub target_fps: Option<f32>,
}

impl Default for MotionBlur {
    fn default() -> Self {
        Self {
            amount: 0.0,
            max: 0.05,
            target_fps: None,
        }
    }
}

/// Why motion blur settings or a field were refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MotionBlurError {
    /// A setting was not finite or out of its range.
    #[error("motion_blur {field} {value} must be finite and in {min}..={max}")]
    OutOfRange {
        /// The field's name.
        field: &'static str,
        /// The value given.
        value: f32,
        /// The smallest value allowed.
        min: f32,
        /// The largest value allowed.
        max: f32,
    },
    /// A frame's duration was not finite and positive.
    #[error("motion_blur frame_seconds {0} must be finite and above 0")]
    FrameSeconds(f32),
    /// A gather input's length didn't match its size.
    #[error("motion_blur {input} has {got} values, not {expected}")]
    InputSize {
        /// Which input.
        input: &'static str,
        /// The values its size needs.
        expected: usize,
        /// The values given.
        got: usize,
    },
    /// A field's values didn't fill its size.
    #[error("motion_blur field of {width} × {height} needs {expected} values, not {got}")]
    FieldSize {
        /// Its width.
        width: u32,
        /// Its height.
        height: u32,
        /// width × height.
        expected: usize,
        /// The values given.
        got: usize,
    },
}

impl MotionBlur {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), MotionBlurError> {
        let fields = [
            ("amount", self.amount, 0.0, 1.0),
            ("max", self.max, 0.0, 1.0),
        ];
        let fps = self
            .target_fps
            .map(|f| ("target_fps", f, MIN_TARGET_FPS, MAX_TARGET_FPS));
        for (field, value, min, max) in fields.into_iter().chain(fps) {
            if !(value.is_finite() && (min..=max).contains(&value)) {
                return Err(MotionBlurError::OutOfRange {
                    field,
                    value,
                    min,
                    max,
                });
            }
        }
        Ok(())
    }

    /// Whether the passes run (a shutter and a longest blur above 0).
    pub fn is_on(&self) -> bool {
        self.amount > 0.0 && self.max > 0.0
    }

    /// The shutter as a fraction of a frame of `frame_seconds`: `amount`, or with a target frame
    /// rate `amount` of the target's frame (Unreal's Target FPS).
    pub fn shutter(&self, frame_seconds: f32) -> Result<f32, MotionBlurError> {
        if !(frame_seconds.is_finite() && frame_seconds > 0.0) {
            return Err(MotionBlurError::FrameSeconds(frame_seconds));
        }
        Ok(match self.target_fps {
            Some(fps) => self.amount / (fps * frame_seconds),
            None => self.amount,
        })
    }

    /// The passes' terms for an output `width` pixels wide and a frame of `frame_seconds`.
    pub fn terms(
        &self,
        width: NonZeroU32,
        frame_seconds: f32,
    ) -> Result<BlurTerms, MotionBlurError> {
        self.validate()?;
        Ok(BlurTerms {
            half_shutter: 0.5 * self.shutter(frame_seconds)?,
            max_radius: 0.5 * self.max * width.get() as f32,
        })
    }
}

/// What the passes need from the settings: half the shutter (motion to radius) and the longest
/// radius, in output pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlurTerms {
    /// Half the shutter: a pixel's motion over the frame times this is its blur radius.
    pub half_shutter: f32,
    /// The longest blur radius in output pixels.
    pub max_radius: f32,
}

impl BlurTerms {
    /// How many tiles around its own a radius of up to `max_radius` reaches (at least 1).
    pub fn reach(&self) -> u32 {
        debug_assert!(self.max_radius.is_finite() && self.max_radius >= 0.0);
        ((self.max_radius / TILE as f32).ceil() as u32).max(1)
    }
}

/// A field of 2D vectors (row-major): motion in UV units, or radius vectors in output pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorField {
    width: NonZeroU32,
    height: NonZeroU32,
    values: Vec<[f32; 2]>,
}

impl VectorField {
    /// A field of `width` × `height` `values`, refused when they don't fill it.
    pub fn new(
        width: NonZeroU32,
        height: NonZeroU32,
        values: Vec<[f32; 2]>,
    ) -> Result<Self, MotionBlurError> {
        let expected = width.get() as usize * height.get() as usize;
        if values.len() != expected {
            return Err(MotionBlurError::FieldSize {
                width: width.get(),
                height: height.get(),
                expected,
                got: values.len(),
            });
        }
        Ok(Self {
            width,
            height,
            values,
        })
    }

    /// Its width.
    pub fn width(&self) -> u32 {
        self.width.get()
    }

    /// Its height.
    pub fn height(&self) -> u32 {
        self.height.get()
    }

    /// Its values, row by row.
    pub fn values(&self) -> &[[f32; 2]] {
        &self.values
    }

    /// The value at (`x`, `y`), clamped to the edges.
    pub fn at(&self, x: i64, y: i64) -> [f32; 2] {
        let x = x.clamp(0, i64::from(self.width()) - 1) as usize;
        let y = y.clamp(0, i64::from(self.height()) - 1) as usize;
        self.values[y * self.width() as usize + x]
    }
}

/// The tiles over an output of `output` pixels.
pub fn tile_count(output: [NonZeroU32; 2]) -> [u32; 2] {
    output.map(|s| s.get().div_ceil(TILE))
}

/// The internal pixel output pixel `p` reads (the motion and depth are at the internal size).
pub fn internal_pixel(p: [u32; 2], output: [NonZeroU32; 2], internal: [NonZeroU32; 2]) -> [u32; 2] {
    [0, 1].map(|i| {
        let at = (p[i] as f32 + 0.5) * internal[i].get() as f32 / output[i].get() as f32;
        (at.floor() as u32).min(internal[i].get() - 1)
    })
}

/// An output pixel's blur radius vector from its `motion` (UV units), before the clamp.
pub fn velocity(motion: [f32; 2], output: [NonZeroU32; 2], terms: &BlurTerms) -> [f32; 2] {
    [0, 1].map(|i| motion[i] * output[i].get() as f32 * terms.half_shutter)
}

/// `v` shortened to at most `max` long.
pub fn clamp_length(v: [f32; 2], max: f32) -> [f32; 2] {
    let length = (v[0] * v[0] + v[1] * v[1]).sqrt();
    match length > max {
        true => v.map(|c| c * (max / length)),
        false => v,
    }
}

/// Each tile's longest radius vector (unclamped; the first in row order on a tie), from the
/// internal-size `motion` for an output of `output` pixels.
pub fn tile_max(motion: &VectorField, output: [NonZeroU32; 2], terms: &BlurTerms) -> VectorField {
    let internal = [motion.width, motion.height];
    let [tw, th] = tile_count(output);
    let [w, h] = output.map(NonZeroU32::get);
    let values = (0..th)
        .flat_map(|ty| (0..tw).map(move |tx| [tx, ty]))
        .map(|[tx, ty]| {
            let pixels = (ty * TILE..((ty + 1) * TILE).min(h))
                .flat_map(|y| (tx * TILE..((tx + 1) * TILE).min(w)).map(move |x| [x, y]));
            longest(pixels.map(|p| {
                let [x, y] = internal_pixel(p, output, internal);
                velocity(motion.at(i64::from(x), i64::from(y)), output, terms)
            }))
        })
        .collect();
    field([tw, th], values)
}

/// Each tile's longest tile maximum within [`BlurTerms::reach`] tiles (the first in row order on a
/// tie), clamped to `max_radius`.
pub fn neighbour_max(tiles: &VectorField, terms: &BlurTerms) -> VectorField {
    let (w, h, r) = (
        i64::from(tiles.width()),
        i64::from(tiles.height()),
        i64::from(terms.reach()),
    );
    let values = (0..h)
        .flat_map(|y| (0..w).map(move |x| [x, y]))
        .map(|[x, y]| {
            let near = (-r..=r)
                .flat_map(|dy| (-r..=r).map(move |dx| [x + dx, y + dy]))
                .filter(|&[tx, ty]| (0..w).contains(&tx) && (0..h).contains(&ty))
                .map(|[tx, ty]| tiles.at(tx, ty));
            clamp_length(longest(near), terms.max_radius)
        })
        .collect();
    field([tiles.width(), tiles.height()], values)
}

/// The longest of `vectors` (the first on a tie; zero when none is longer than zero).
fn longest(vectors: impl Iterator<Item = [f32; 2]>) -> [f32; 2] {
    let (mut best, mut most) = ([0.0; 2], 0.0);
    for v in vectors {
        let l = length_squared(v);
        if l > most {
            (best, most) = (v, l);
        }
    }
    best
}

/// The squared length of `v`.
fn length_squared(v: [f32; 2]) -> f32 {
    v[0] * v[0] + v[1] * v[1]
}

/// A field of `size` (its values are built to fill it).
fn field(size: [u32; 2], values: Vec<[f32; 2]>) -> VectorField {
    debug_assert_eq!(values.len(), size[0] as usize * size[1] as usize);
    VectorField {
        width: NonZeroU32::new(size[0]).unwrap_or(NonZeroU32::MIN),
        height: NonZeroU32::new(size[1]).unwrap_or(NonZeroU32::MIN),
        values,
    }
}

/// What the reconstruction reads: the output-size colour (RGBA) and the internal-size reverse-Z
/// depth and motion (UV units), with the terms that linearize the depth.
#[derive(Debug, Clone, Copy)]
pub struct GatherInputs<'a> {
    /// Colour at the output size, row by row.
    pub color: &'a [[f32; 4]],
    /// The output's size.
    pub output: [NonZeroU32; 2],
    /// Reverse-Z depth at the internal size (the motion's), row by row.
    pub depth: &'a [f32],
    /// Motion at the internal size.
    pub motion: &'a VectorField,
    /// Linearize depth: z = −(x·d + y) / (z·d + w).
    pub depth_terms: [f32; 4],
}

/// The blurred image (`motion_blur_gather`'s CPU reference): each pixel and [`SIDE_TAPS`] taps a
/// side along its tile neighbourhood's vector, weighted by McGuire et al.'s three cases. Pixels
/// whose neighbourhood moves under half a pixel are copied.
pub fn reconstruct(
    inputs: &GatherInputs<'_>,
    terms: &BlurTerms,
) -> Result<Vec<[f32; 4]>, MotionBlurError> {
    let [w, h] = inputs.output.map(NonZeroU32::get);
    let internal = [inputs.motion.width, inputs.motion.height];
    check_len("color", inputs.color.len(), (w * h) as usize)?;
    check_len("depth", inputs.depth.len(), inputs.motion.values.len())?;
    let neighbours = neighbour_max(&tile_max(inputs.motion, inputs.output, terms), terms);
    let pixel = |p: [i64; 2]| {
        let q = [
            p[0].clamp(0, i64::from(w) - 1),
            p[1].clamp(0, i64::from(h) - 1),
        ];
        let [ix, iy] = internal_pixel(q.map(|c| c as u32), inputs.output, internal);
        let at = (iy * internal[0].get() + ix) as usize;
        let v = velocity(inputs.motion.values[at], inputs.output, terms);
        Sample {
            color: inputs.color[(q[1] * i64::from(w) + q[0]) as usize],
            radius: length(clamp_length(v, terms.max_radius)).max(0.5),
            z: far_or(linear_depth(inputs.depth_terms, inputs.depth[at])),
        }
    };
    let out = (0..i64::from(h))
        .flat_map(|y| (0..i64::from(w)).map(move |x| [x, y]))
        .map(|x| {
            let vn = neighbours.at(x[0] / i64::from(TILE), x[1] / i64::from(TILE));
            gather_pixel(x, vn, [w, h], &pixel)
        })
        .collect();
    Ok(out)
}

/// What the gather reads at a pixel.
#[derive(Debug, Clone, Copy)]
struct Sample {
    color: [f32; 4],
    radius: f32,
    z: f32,
}

/// One output pixel `x` of the gather along `vn`.
fn gather_pixel(
    x: [i64; 2],
    vn: [f32; 2],
    size: [u32; 2],
    pixel: &impl Fn([i64; 2]) -> Sample,
) -> [f32; 4] {
    let centre = pixel(x);
    if length_squared(vn) <= 0.25 {
        return centre.color;
    }
    let mut weight = 1.0 / centre.radius;
    let mut sum = [0, 1, 2].map(|c| centre.color[c] * weight);
    let jitter = noise(x);
    for i in 0..2 * SIDE_TAPS {
        let side = if i < SIDE_TAPS { -1.0 } else { 1.0 };
        let t = side * ((i % SIDE_TAPS + 1) as f32 - jitter) / SIDE_TAPS as f32;
        let y = [0, 1].map(|c| {
            let at = (x[c] as f32 + vn[c] * t + 0.5).floor() as i64;
            at.clamp(0, i64::from(size[c]) - 1)
        });
        let d = (((y[0] - x[0]).pow(2) + (y[1] - x[1]).pow(2)) as f32).sqrt();
        let tap = pixel(y);
        let a = closer(tap.z, centre.z) * cone(d, tap.radius)
            + closer(centre.z, tap.z) * cone(d, centre.radius)
            + cylinder(d, tap.radius) * cylinder(d, centre.radius) * 2.0;
        weight += a;
        sum = [0, 1, 2].map(|c| sum[c] + tap.color[c] * a);
    }
    [
        sum[0] / weight,
        sum[1] / weight,
        sum[2] / weight,
        centre.color[3],
    ]
}

/// Refuses an input of `got` values where `expected` are needed.
fn check_len(input: &'static str, got: usize, expected: usize) -> Result<(), MotionBlurError> {
    match got == expected {
        true => Ok(()),
        false => Err(MotionBlurError::InputSize {
            input,
            expected,
            got,
        }),
    }
}

/// A fixed per-pixel jitter in [0, 1): an integer hash, so the GPU computes the same bits.
pub fn noise(p: [i64; 2]) -> f32 {
    let mut h = (p[0] as u32).wrapping_mul(0x8da6_b343) ^ (p[1] as u32).wrapping_mul(0xd816_3841);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0
}

/// Reverse-Z depth `d` linearized by `terms`.
fn linear_depth(terms: [f32; 4], d: f32) -> f32 {
    -(terms[0] * d + terms[1]) / (terms[2] * d + terms[3])
}

/// `z`, or far for the sky and anything not finite and positive.
fn far_or(z: f32) -> f32 {
    if z > 0.0 && z < FAR_Z { z } else { FAR_Z }
}

/// How much depth `a` is in front of `b`: 1 at or in front, 0 once behind by `SOFT_Z` of the
/// nearer.
fn closer(a: f32, b: f32) -> f32 {
    (1.0 - (a - b) / (SOFT_Z * a.min(b))).clamp(0.0, 1.0)
}

/// A blur of radius `l` covers a tap `d` away this much, measured to the tap pixel's near edge.
fn cone(d: f32, l: f32) -> f32 {
    (1.0 - (d - 0.5) / l).clamp(0.0, 1.0)
}

/// A blur of radius `l` covers distance `d` (a soft step at `l`).
fn cylinder(d: f32, l: f32) -> f32 {
    let t = ((d - 0.95 * l) / (1.05 * l - 0.95 * l)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// The length of `v`.
fn length(v: [f32; 2]) -> f32 {
    length_squared(v).sqrt()
}
