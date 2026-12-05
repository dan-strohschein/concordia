//! Automatic UV unwrapping and the UV quality metrics it is measured with.

mod bisect;
mod chart;
mod cholesky;
#[cfg(feature = "corpus")]
pub mod corpus;
mod flatten;
mod geom;
mod input;
mod lscm;
mod merge;
/// The UV quality metrics (the `concordia-uv-metrics` crate).
pub use concordia_uv_metrics as metrics;
mod occupancy;
mod order;
mod outline;
mod pack;
#[cfg(all(test, feature = "corpus"))]
mod packer_alone;
mod skyline;
mod solve;
mod split;
mod stretch;
mod topology;
mod unwrap;

pub use input::{UnwrapError, UnwrapInput, UnwrapSettings};
pub use metrics::{MetricSettings, MetricsError, UvMesh, UvMetrics, measure, uv_hash};
pub use unwrap::{ALGORITHM_VERSION, StageTimes, Unwrapped, remap, unwrap, unwrap_timed};
