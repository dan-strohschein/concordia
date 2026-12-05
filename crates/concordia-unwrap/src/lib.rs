//! Automatic UV unwrapping and the UV quality metrics it is measured with.

mod chart;
mod cholesky;
#[cfg(feature = "corpus")]
pub mod corpus;
mod flatten;
mod geom;
mod input;
mod lscm;
pub mod metrics;
mod order;
mod outline;
mod pack;
mod skyline;
mod solve;
mod stretch;
mod topology;
mod unwrap;

pub use input::{UnwrapError, UnwrapInput, UnwrapSettings};
pub use metrics::{MetricSettings, MetricsError, UvMesh, UvMetrics, measure, uv_hash};
pub use unwrap::{ALGORITHM_VERSION, Unwrapped, remap, unwrap};
