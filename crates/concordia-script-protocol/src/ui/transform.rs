//! A widget's render transform and colour multiply (M21 21.49, ADR-0484): Unreal's
//! `UWidget::SetRenderTransform` (`FWidgetTransform`: translation, scale, shear, angle),
//! `SetRenderTransformPivot`, `SetRenderOpacity` and `UUserWidget::SetColorAndOpacity`; Godot's
//! `Control.scale`, `rotation`, `pivot_offset`, `CanvasItem.modulate` and `self_modulate`.
//! Layout ignores both: the box is laid out, then drawn (and hit) through the transform.

use concordia_core::math::{Affine2, Vec2};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::ui::error::{UiError, finite};
use crate::ui::geom::Rect;

/// The largest scale magnitude a render transform takes.
pub const MAX_RENDER_SCALE: f32 = 1000.0;

/// How a laid-out box is drawn: scaled, sheared and turned about its pivot, then moved. The
/// subtree follows (transforms compose down the tree), and hit testing follows the drawing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "UI", default)]
#[serde(default, deny_unknown_fields)]
pub struct RenderTransform {
    /// Offset in UI pixels, after the rest (Unreal's `Translation`).
    pub translate: [f32; 2],
    /// Scale per axis (Godot's `scale`; negative mirrors).
    pub scale: [f32; 2],
    /// Shear in degrees per axis (Unreal's `Shear`).
    pub shear: [f32; 2],
    /// Clockwise turn in degrees (Unreal's `Angle`; Godot's `rotation_degrees`, y down).
    pub angle: f32,
    /// The pivot as a fraction of the box (Unreal's render transform pivot; 0.5, 0.5 the center).
    pub pivot: [f32; 2],
    /// Added to the pivot, in UI pixels (Godot's `pivot_offset`, with `pivot` 0, 0).
    pub pivot_offset: [f32; 2],
}

impl Default for RenderTransform {
    fn default() -> Self {
        Self {
            translate: [0.0; 2],
            scale: [1.0; 2],
            shear: [0.0; 2],
            angle: 0.0,
            pivot: [0.5; 2],
            pivot_offset: [0.0; 2],
        }
    }
}

impl RenderTransform {
    /// Whether it draws the box where layout put it.
    pub fn is_identity(&self) -> bool {
        self.translate == [0.0; 2]
            && self.scale == [1.0; 2]
            && self.shear == [0.0; 2]
            && self.angle == 0.0
    }

    /// Checks every value is finite, scales within ±[`MAX_RENDER_SCALE`] and shears under 90°.
    pub fn check(&self, component: &'static str) -> Result<(), UiError> {
        let all = [
            self.translate[0],
            self.translate[1],
            self.scale[0],
            self.scale[1],
            self.shear[0],
            self.shear[1],
            self.angle,
            self.pivot[0],
            self.pivot[1],
            self.pivot_offset[0],
            self.pivot_offset[1],
        ];
        finite(component, "render", &all)?;
        if self.scale.iter().any(|s| s.abs() > MAX_RENDER_SCALE) {
            return Err(UiError::field(
                component,
                "render/scale",
                format!("must lie within ±{MAX_RENDER_SCALE}"),
            ));
        }
        if self.shear.iter().any(|s| s.abs() >= 89.0) {
            return Err(UiError::field(
                component,
                "render/shear",
                "must lie within ±89 degrees",
            ));
        }
        Ok(())
    }

    /// The map from layout space to drawn space for a box laid out at `rect` (same units).
    pub fn affine(&self, rect: Rect) -> Affine2 {
        if self.is_identity() {
            return Affine2::IDENTITY;
        }
        let pivot = Vec2::new(
            rect.x + rect.w * self.pivot[0] + self.pivot_offset[0],
            rect.y + rect.h * self.pivot[1] + self.pivot_offset[1],
        );
        let shear = Affine2::from_cols_array(&[
            1.0,
            self.shear[1].to_radians().tan(),
            self.shear[0].to_radians().tan(),
            1.0,
            0.0,
            0.0,
        ]);
        Affine2::from_translation(pivot + Vec2::from(self.translate))
            * Affine2::from_angle(self.angle.to_radians())
            * shear
            * Affine2::from_scale(Vec2::from(self.scale))
            * Affine2::from_translation(-pivot)
    }
}

/// How a node's own drawing combines with what is under it (M21 21.93; Godot's
/// `CanvasItemMaterial.blend_mode`). The UI blends in linear colour; children blend their own way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum UiBlend {
    /// Over what is under it by its alpha (Unreal's and Godot's default).
    #[default]
    Mix,
    /// Adds its colour times its alpha (`dst + c·a`).
    Add,
    /// Subtracts its colour times its alpha (`dst − c·a`), keeping the target's alpha.
    Subtract,
}

impl UiBlend {
    /// Whether this is the default, [`Mix`](Self::Mix).
    pub fn is_mix(&self) -> bool {
        *self == Self::Mix
    }
}

/// Multiplies colours: linear RGBA, each in 0..=`MAX_MODULATE` (1 leaves them).
pub type Modulate = [f32; 4];

/// The largest modulate channel (Godot allows overbright modulation).
pub const MAX_MODULATE: f32 = 16.0;

/// No change.
pub const WHITE: Modulate = [1.0; 4];

/// Checks a modulate's channels are finite and in 0..=[`MAX_MODULATE`].
pub fn check_modulate(component: &'static str, field: &str, m: &Modulate) -> Result<(), UiError> {
    finite(component, field, m)?;
    match m.iter().all(|c| (0.0..=MAX_MODULATE).contains(c)) {
        true => Ok(()),
        false => Err(UiError::field(
            component,
            field,
            format!("channels must lie in 0..={MAX_MODULATE}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_leaves_points_and_scale_works_about_the_center() {
        let r = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert_eq!(RenderTransform::default().affine(r), Affine2::IDENTITY);
        let t = RenderTransform {
            scale: [2.0, 2.0],
            ..RenderTransform::default()
        };
        // The center (60, 45) stays; the top-left corner moves away from it by 2×.
        let a = t.affine(r);
        assert_eq!(
            a.transform_point2(Vec2::new(60.0, 45.0)),
            Vec2::new(60.0, 45.0)
        );
        assert_eq!(
            a.transform_point2(Vec2::new(10.0, 20.0)),
            Vec2::new(-40.0, -5.0)
        );
    }

    #[test]
    fn a_quarter_turn_about_a_pixel_pivot_is_clockwise_on_screen() {
        let t = RenderTransform {
            angle: 90.0,
            pivot: [0.0; 2],
            pivot_offset: [0.0; 2],
            ..RenderTransform::default()
        };
        let p = t
            .affine(Rect::new(0.0, 0.0, 10.0, 10.0))
            .transform_point2(Vec2::new(10.0, 0.0));
        // +x turns to +y (down): clockwise with y down.
        assert!((p - Vec2::new(0.0, 10.0)).length() < 1e-5, "{p:?}");
    }

    #[test]
    fn checks_name_the_field() {
        let bad = RenderTransform {
            scale: [f32::NAN, 1.0],
            ..RenderTransform::default()
        };
        assert!(bad.check("UiNode").is_err());
        assert!(check_modulate("UiNode", "modulate", &[1.0, 1.0, 1.0, -0.5]).is_err());
        assert!(check_modulate("UiNode", "modulate", &WHITE).is_ok());
    }
}
