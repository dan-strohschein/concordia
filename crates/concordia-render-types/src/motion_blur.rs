//! Motion blur (M16 16.5, ADR-0344): the settings on the `Camera` and the CPU reference of the tile
//! passes `motion_blur.slang` must match (tested).
//!
//! McGuire, Hennessy, Bukowski and Osman, *A Reconstruction Filter for Plausible Motion Blur* (I3D
//! 2012): each output pixel's blur is a radius vector, half its motion over the shutter, in output
//! pixels. `tile_max` keeps each [`TILE`]-pixel tile's longest vector, `neighbour_max` the longest
//! over the tiles a radius can reach (clamped to the longest blur allowed), and the reconstruction
//! gathers along it with depth-aware weights (GPU only).

use std::num::NonZeroU32;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A tile's side in output pixels.
pub const TILE: u32 = 20;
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
