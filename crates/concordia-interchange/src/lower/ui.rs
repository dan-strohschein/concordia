//! UI scaling: the document's canvas size and stretch rules as a `concordia-ui` `UiRoot`, which
//! every UI root an import makes starts from (Godot's UI nodes map in M5 5.6).

use concordia_ui::{Aspect, Stretch, UiBlendSpace, UiRoot};

use super::ctx::{Ctx, entry, source};
use crate::error::IxError;
use crate::model::{IxAspect, IxDocument, IxStretch, IxUiBlendSpace, IxUiScaling};
use crate::report::{ReportCategory, Severity};

/// The UI root `scaling` describes (screen space, z 0), checked.
pub fn ui_root(scaling: &IxUiScaling) -> Result<UiRoot, IxError> {
    let root = UiRoot {
        canvas: scaling.canvas.map(|v| v as f32),
        stretch: match scaling.stretch {
            IxStretch::Disabled => Stretch::Disabled,
            IxStretch::Scale => Stretch::Scale,
        },
        aspect: match scaling.aspect {
            IxAspect::Ignore => Aspect::Ignore,
            IxAspect::Keep => Aspect::Keep,
            IxAspect::KeepWidth => Aspect::KeepWidth,
            IxAspect::KeepHeight => Aspect::KeepHeight,
            IxAspect::Expand => Aspect::Expand,
        },
        blend_space: match scaling.blend_space {
            IxUiBlendSpace::Linear => UiBlendSpace::Linear,
            IxUiBlendSpace::Srgb => UiBlendSpace::Srgb,
        },
        ..UiRoot::default()
    };
    root.check().map_err(|e| IxError::Invalid {
        at: "ui".into(),
        problem: e.to_string(),
    })?;
    Ok(root)
}

/// Reports where the document's UI scaling goes (or that it is invalid).
pub(crate) fn report_ui_scaling(doc: &IxDocument, ctx: &mut Ctx<'_>) {
    let Some(scaling) = &doc.ui else { return };
    let (severity, message) = match ui_root(scaling) {
        Ok(root) => (
            Severity::Info,
            format!(
                "UI roots this import makes use a {:?} canvas, stretch {:?}, aspect {:?}, \
                 blending in {:?} colour",
                root.canvas, root.stretch, root.aspect, root.blend_space
            ),
        ),
        Err(e) => (
            Severity::Dropped,
            format!("{e}; UI roots keep the engine's defaults"),
        ),
    };
    ctx.report(entry(
        severity,
        ReportCategory::Document,
        source("", "ui", ""),
        "ui_scaling",
        message,
    ));
}
