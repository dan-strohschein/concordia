//! Post-processing on the scene's HDR (M16, ADR-0018): passes named `post.*`.

pub(crate) mod dof;
pub(crate) mod grade;
pub(crate) mod histogram_view;
pub(crate) mod lens;
pub(crate) mod motion_blur;
