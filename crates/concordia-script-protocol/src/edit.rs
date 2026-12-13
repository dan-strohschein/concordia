//! Hierarchy and field edits from scripts (M21 21.37): parenting an entity (Unreal's
//! `UPanelWidget::AddChild` and `AttachToActor`, Godot's `add_child` / `reparent` /
//! `remove_child`), removing an entity with its descendants (`RemoveFromParent` of a widget,
//! `DestroyActor` of an actor with attached children, Godot's `queue_free`), and setting fields of
//! an engine component without a mirror of its type (a JSON merge patch, RFC 7396; Unreal's
//! property setters such as `UCameraComponent::SetFieldOfView`, Godot's property writes).

pub use concordia_core::patch::merge_patch;

/// The largest patch, in bytes of JSON.
pub const MAX_PATCH_BYTES: usize = 64 * 1024;

/// Checks a patch: a component name and a JSON object of at most [`MAX_PATCH_BYTES`]; returns
/// the parsed object.
pub fn check_patch(component: &str, patch: &str) -> Result<serde_json::Value, String> {
    if component.trim().is_empty() {
        return Err("a patch needs a component name".into());
    }
    if patch.len() > MAX_PATCH_BYTES {
        return Err(format!(
            "{component} patch: {} bytes, at most {MAX_PATCH_BYTES}",
            patch.len()
        ));
    }
    match serde_json::from_str(patch) {
        Ok(value @ serde_json::Value::Object(_)) => Ok(value),
        Ok(_) => Err(format!("{component} patch: must be a JSON object")),
        Err(e) => Err(format!("{component} patch: not JSON: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn patches_are_named_objects_of_bounded_size() {
        assert!(check_patch("Camera", r#"{"priority": 2}"#).is_ok());
        assert!(check_patch("", "{}").is_err());
        assert!(check_patch("Camera", "[1]").is_err());
        assert!(check_patch("Camera", "{").is_err());
        let big = format!(r#"{{"a": "{}"}}"#, "x".repeat(MAX_PATCH_BYTES));
        assert!(check_patch("Camera", &big).is_err());
    }

    #[test]
    fn merges_into_nested_variants() {
        let mut camera = json!({"projection": {"Perspective": {"fov_y": 1.0, "near": 0.1}}});
        merge_patch(
            &mut camera,
            &json!({"projection": {"Perspective": {"fov_y": 0.5}}}),
        );
        assert_eq!(
            camera,
            json!({"projection": {"Perspective": {"fov_y": 0.5, "near": 0.1}}})
        );
        merge_patch(&mut camera, &json!({"projection": null}));
        assert_eq!(camera, json!({}));
    }
}
