//! The animation editor's edits (M20 20.3, ADR-0421): `anim.clip_apply` (structured edits, one
//! undo step per call, all or nothing) and `anim.clip_copy` (Create Editable Copy).

mod apply;
mod copy;
mod imported;

pub use apply::{AnimClipApply, ClipApplyParams, ClipApplyResult};
pub use copy::{AnimClipCopy, ClipCopyParams, ClipCopyResult};
pub(crate) use imported::imported_layout;
