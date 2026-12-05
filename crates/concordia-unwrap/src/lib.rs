//! Automatic UV unwrapping and the UV quality metrics it is measured with.

#[cfg(feature = "corpus")]
pub mod corpus;
/// The UV quality metrics (the `concordia-uv-metrics` crate).
pub use concordia_uv_metrics as metrics;

pub use metrics::{MetricSettings, MetricsError, UvMesh, UvMetrics, measure, uv_hash};
