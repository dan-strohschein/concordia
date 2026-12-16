//! The network wire format (M22, ADR-0461). Property values are `concordia-reflect`'s canonical
//! wire bytes (`concordia_reflect::wire`); this crate adds what the network needs on top: bit
//! packing ([`BitWriter`], [`BitReader`]), [`Quantize`]d numbers, deltas against an acknowledged
//! baseline ([`delta`]), value encoding ([`codec`]) and the version [`handshake`].

mod bits;
pub mod codec;
pub mod delta;
mod error;
pub mod handshake;
mod quantize;

pub use bits::{BitReader, BitWriter};
pub use codec::ValueShape;
pub use delta::{Baseline, DeltaHeader, PropertyIndex, PropertyValues};
pub use error::WireError;
pub use handshake::BuildIdentity;
pub use quantize::Quantize;
