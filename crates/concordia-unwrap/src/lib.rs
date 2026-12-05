//! Automatic UV unwrapping and the UV quality metrics it is measured with.

mod chart;
#[cfg(feature = "corpus")]
pub mod corpus;
mod flatten;
mod geom;
mod input;
mod lscm;
pub mod metrics;
mod pack;
mod skyline;
mod solve;
mod topology;
mod unwrap;

pub use input::{UnwrapError, UnwrapInput, UnwrapSettings};
pub use metrics::{MetricSettings, MetricsError, UvMesh, UvMetrics, measure, uv_hash};
pub use unwrap::{Unwrapped, unwrap};
