//! An entity's look from scripts (M21 21.39, ADR-0454): overlay materials (Unreal 5.1's Overlay
//! Material, Godot's `material_overlay`), per-entity material parameters (a Dynamic Material
//! Instance's `SetScalarParameterValue`/`SetVectorParameterValue` on the entity's
//! `MaterialParams`, Godot's `set_instance_shader_parameter`) and a hit flash (a parameter set,
//! then eased back by a tween, as a timeline drives one in Unreal).

use concordia_core::id::EntityId;
use concordia_script_protocol::Target;
use concordia_script_protocol::overlay::MaterialOverlay;
use concordia_script_protocol::reference::AssetRef;
use concordia_script_protocol::tween::Transition;
use serde_json::json;

use super::RunCtx;

/// The component per-entity material parameters live in.
const PARAMS: &str = "MaterialParams";

impl RunCtx<'_> {
    /// Draws `material` over `entity`'s mesh (`SetOverlayMaterial`, Godot's
    /// `material_overlay = …`), replacing an overlay it has.
    pub fn set_material_overlay(
        &mut self,
        entity: impl Into<Target>,
        material: AssetRef,
    ) -> Result<(), String> {
        self.insert(entity, &MaterialOverlay::new(material))
    }

    /// Takes `entity`'s overlay off (Godot's `material_overlay = null`).
    pub fn clear_material_overlay(&mut self, entity: impl Into<Target>) {
        self.remove::<MaterialOverlay>(entity);
    }

    /// Sets per-instance float parameter `name` of `entity`'s materials (it needs a
    /// `MaterialParams`; the importer gives one to nodes with instance uniforms).
    pub fn set_material_scalar(
        &mut self,
        entity: impl Into<Target>,
        name: &str,
        value: f32,
    ) -> Result<(), String> {
        check_finite(name, &[value])?;
        self.patch(
            entity,
            PARAMS,
            &json!({ "values": { name: { "Float": value } } }),
        )
    }

    /// Sets per-instance colour parameter `name` (linear RGBA).
    pub fn set_material_color(
        &mut self,
        entity: impl Into<Target>,
        name: &str,
        rgba: [f32; 4],
    ) -> Result<(), String> {
        check_finite(name, &rgba)?;
        self.patch(
            entity,
            PARAMS,
            &json!({ "values": { name: { "Color": rgba } } }),
        )
    }

    /// Flashes float parameter `name` of `entity`'s materials: set to `peak` at once, then eased
    /// back to `rest` over `seconds` (a hit flash or drain pulse). The tween starts next tick and
    /// dies with `entity`; its handle.
    pub fn flash_material_scalar(
        &mut self,
        entity: EntityId,
        name: &str,
        peak: f32,
        rest: f32,
        seconds: f32,
    ) -> Result<u64, String> {
        check_finite(name, &[peak, rest, seconds])?;
        self.set_material_scalar(entity, name, peak)?;
        let field = format!("/values/{}/Float", pointer_token(name));
        let mut tween = self.create_tween();
        tween
            .tween_property(Some(entity), PARAMS, &field, &[rest], seconds)
            .from(&[peak])
            .trans(Transition::Quad);
        self.play_tween(entity, &tween)
    }
}

/// Refuses parameter values that aren't finite.
fn check_finite(name: &str, values: &[f32]) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("a material parameter needs a name".into());
    }
    match values.iter().all(|v| v.is_finite()) {
        true => Ok(()),
        false => Err(format!("material parameter {name:?} values must be finite")),
    }
}

/// `name` escaped as one JSON pointer token (RFC 6901).
fn pointer_token(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}
