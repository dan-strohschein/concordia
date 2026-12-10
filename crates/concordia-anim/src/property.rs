//! Property tracks (M21 21.20, ADR-0443): the one evaluator that samples keys on reflected
//! component fields (the shared Hermite curves, quaternion slerp, Euler angles, held values),
//! blends them in poses like bones, and writes them into the play world through reflection.

mod blend;
mod bound;
pub(crate) mod field;
mod system;
mod write;

pub use blend::PropertySample;
pub(crate) use blend::{PropertyBlend, blend_toward, upsert};
pub use bound::{BoundProperty, PropertyTarget, track_key};
pub use field::FieldCodecs;
pub use system::{PROPERTIES, add_property_writer};
pub use write::{PropertyWriteError, write_sample};
