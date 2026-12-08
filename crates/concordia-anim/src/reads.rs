//! The animation editor's reads (M20 20.2, ADR-0420): one clip in full (`anim.clip_get`), a
//! model's skeleton (`anim.skeleton`) and the project's clips (`anim.clips`). All read-only.

mod clip_get;
mod clips;
mod curve_sample;
mod resolve;
mod skeleton;

pub use clip_get::{
    AnimClipGet, BonePart, BoneRow, BoneSamples, ClipGetParams, ClipGetResult, ClipKind, EventRow,
};
pub use clips::{AnimClips, ClipRow, ClipsParams, ClipsResult};
pub use curve_sample::{AnimCurveSample, CurveSampleParams, CurveSampleResult, MAX_CURVE_SAMPLES};
pub use resolve::{ResolvedClip, resolve_clip};
pub use skeleton::{AnimSkeleton, SkeletonBone, SkeletonParams, SkeletonResult, model_skin};
