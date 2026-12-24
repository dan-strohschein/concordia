//! Hierarchy and field edits (M21 21.37): parenting (UMG's `AddChild`, Godot's `add_child` /
//! `reparent` / `remove_child`), removing an entity with its descendants (`RemoveFromParent`,
//! `DestroyActor`, Godot's `queue_free`) and merge patches into engine components a module has no
//! type for (property writes such as `UCameraComponent::SetFieldOfView` and Godot's
//! `Camera3D.fov`). They apply at the end of the phase, after the run's other commands.

use concordia_script_protocol::edit::check_patch;
use concordia_script_protocol::{Command, Target};

use super::RunCtx;

/// The largest vertical field of view, in degrees (Godot's `Camera3D.fov` range).
pub const MAX_FOV_DEGREES: f32 = 179.0;

impl RunCtx<'_> {
    /// Parents `child` under `parent` (either may be a spawn of this run); a cycle is refused
    /// when it applies.
    pub fn set_parent(&mut self, child: impl Into<Target>, parent: impl Into<Target>) {
        self.out.commands.push(Command::SetParent {
            child: child.into(),
            parent: Some(parent.into()),
        });
    }

    /// Makes `child` a root (Godot's `remove_child` without freeing it).
    pub fn clear_parent(&mut self, child: impl Into<Target>) {
        self.out.commands.push(Command::SetParent {
            child: child.into(),
            parent: None,
        });
    }

    /// Despawns `target` and every descendant (a widget's `RemoveFromParent`, Godot's
    /// `queue_free`).
    pub fn despawn_tree(&mut self, target: impl Into<Target>) {
        self.out.commands.push(Command::DespawnTree(target.into()));
    }

    /// Moves UI node `child` to place `index` among the UI nodes under its parent (M21 21.109;
    /// Godot's `move_child`, UMG's `InsertChildAt`): negative counts from the end (-1 last), out
    /// of range clamps. The siblings' `UiNode.order` are renumbered 0.. when it applies (a
    /// `child` without a `UiNode` is refused there).
    pub fn move_child(&mut self, child: impl Into<Target>, index: i32) {
        self.out.commands.push(Command::MoveChild {
            child: child.into(),
            index,
        });
    }

    /// Merges `patch` (a JSON object, RFC 7396) into `target`'s component `component` when it
    /// applies; the result is checked as the component's type there (a refused patch is logged
    /// and changes nothing).
    pub fn patch(
        &mut self,
        target: impl Into<Target>,
        component: &str,
        patch: &serde_json::Value,
    ) -> Result<(), String> {
        let text = patch.to_string();
        check_patch(component, &text)?;
        self.out.commands.push(Command::Patch {
            target: target.into(),
            component: component.to_owned(),
            patch: text,
        });
        Ok(())
    }

    /// Sets a perspective camera's vertical field of view in degrees (Godot's `Camera3D.fov`;
    /// Unreal's `SetFieldOfView` takes the horizontal angle: convert with the aspect ratio).
    pub fn set_field_of_view(
        &mut self,
        camera: impl Into<Target>,
        vertical_degrees: f32,
    ) -> Result<(), String> {
        match vertical_degrees.is_finite()
            && vertical_degrees > 0.0
            && vertical_degrees <= MAX_FOV_DEGREES
        {
            true => {
                let fov_y = vertical_degrees.to_radians();
                let patch = serde_json::json!({"projection": {"Perspective": {"fov_y": fov_y}}});
                self.patch(camera, "Camera", &patch)
            }
            false => Err(format!(
                "field of view must be in (0, {MAX_FOV_DEGREES}] degrees, got {vertical_degrees}"
            )),
        }
    }
}
