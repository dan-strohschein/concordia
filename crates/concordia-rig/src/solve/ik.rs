//! IK solvers: two-bone, FABRIK and CCD (12.3, ADR-0261). Pure, deterministic and allocation-free.

mod ccd;
mod chain;
mod error;
mod fabrik;
mod two_bone;

pub use ccd::{ccd, ccd_observed};
pub use chain::{ChainJoint, ChainResult, JointLimit, MAX_CHAIN_JOINTS};
pub use error::IkError;
pub use fabrik::fabrik;
pub use two_bone::{TwoBoneResult, two_bone};
