//! `res://scripts/door.gd`: a door that swings open about its hinge once a body enters its
//! trigger. The trigger's `body_entered` is its `ContactBegan`; the hinge's `rotation.y` is
//! [`Door::yaw`], a [`Pose`] on the hinge. `yaw` starts at 0: Godot starts from the hinge's own
//! `rotation.y`, so a hinge with a rest yaw needs `yaw` set to it.

use concordia_reflect::Reflect;
use concordia_script_guest::{EntityId, RunCtx};
use serde::{Deserialize, Serialize};

use crate::engine::ContactBegan;
use crate::godot::{deg_to_rad, move_toward};
use crate::pose::Pose;

/// GDScript class `Door` (res://scripts/door.gd:1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.Door", default)]
pub struct Door {
    /// `@export var hinge: Node3D` (res://scripts/door.gd:6).
    pub hinge: Option<EntityId>,
    /// `@export var trigger: Area3D` (res://scripts/door.gd:7).
    pub trigger: Option<EntityId>,
    /// `@export var open_yaw_degrees: float = -100.0` (res://scripts/door.gd:8).
    pub open_yaw_degrees: f64,
    /// `@export var speed_degrees_per_second: float = 90.0` (res://scripts/door.gd:9).
    pub speed_degrees_per_second: f64,
    /// `var is_open: bool = false` (res://scripts/door.gd:11).
    pub is_open: bool,
    /// The hinge's `rotation.y` in radians.
    pub yaw: f64,
}

impl Default for Door {
    fn default() -> Self {
        Self {
            hinge: None,
            trigger: None,
            open_yaw_degrees: -100.0,
            speed_degrees_per_second: 90.0,
            is_open: false,
            yaw: 0.0,
        }
    }
}

/// Signal `opened` (res://scripts/door.gd:4), on the door.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.Opened", default)]
pub struct Opened {
    /// The door's new state (always true).
    pub open: bool,
}

impl Door {
    /// GDScript `func _physics_process` (res://scripts/door.gd:18): whether the hinge moved.
    pub fn physics_process(&mut self, delta: f64) -> bool {
        if !self.is_open {
            return false;
        }
        let target = deg_to_rad(self.open_yaw_degrees);
        let step = deg_to_rad(self.speed_degrees_per_second) * delta;
        let yaw = move_toward(self.yaw, target, step);
        let moved = yaw != self.yaw;
        self.yaw = yaw;
        moved
    }

    /// GDScript `func _on_body_entered` (res://scripts/door.gd:25): `Some` when it opens now.
    pub fn on_body_entered(&mut self) -> Option<Opened> {
        if self.is_open {
            return None;
        }
        self.is_open = true;
        Some(Opened { open: true })
    }
}

/// `grove.door`: opens on a contact delivered to its trigger, then swings the hinge.
pub(crate) fn run(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let contacts = ctx.signals::<ContactBegan>()?;
    let dt = f64::from(ctx.dt());
    let ids = ctx.ids().to_vec();
    let mut doors: Vec<Door> = ctx.read()?;
    for (id, door) in ids.into_iter().zip(&mut doors) {
        let entered = door
            .trigger
            .is_some_and(|t| contacts.iter().any(|(target, _)| *target == t));
        if entered && let Some(opened) = door.on_body_entered() {
            ctx.signal(id, &opened)?;
        }
        if door.physics_process(dt)
            && let Some(hinge) = door.hinge
        {
            let pose = Pose {
                y: None,
                yaw: Some(door.yaw),
            };
            ctx.insert(hinge, &pose)?;
        }
    }
    ctx.write(&doors)
}
