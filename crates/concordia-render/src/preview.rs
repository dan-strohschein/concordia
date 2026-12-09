//! The editors' preview renders (M18 18.23, M20 20.1): a material on a shape, or a character
//! at one frame of a clip, each in a little world of its own drawn in the render thread's
//! preview slot, so editors show drafts without touching the open scene.

mod anim;
mod anim_graph;
mod material;
mod stage;

pub use anim::{
    AnimOverlays, AnimRender, AnimRenderParams, AnimRenderResult, JointPoint, RenderedStats,
};
pub use anim_graph::{AnimGraphPreview, AnimGraphPreviewParams, AnimGraphPreviewResult};
pub use material::{MaterialPreview, MaterialPreviewParams, MaterialPreviewResult, PreviewShape};
pub use stage::{MAX_PREVIEW_SIZE, PreviewBackground, PreviewLighting};
