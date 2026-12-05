//! Automatic UV unwrapping and the UV quality metrics it is measured with.

#[cfg(feature = "corpus")]
pub mod corpus;
pub mod metrics;

pub use metrics::{MetricSettings, MetricsError, UvMesh, UvMetrics, measure, uv_hash};
