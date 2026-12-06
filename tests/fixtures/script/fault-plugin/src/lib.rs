//! A plugin that panics on purpose: its system `acme.faults.explode` and its method
//! `faults.boom` panic, and with `describe_panic` its registration does. The native host must
//! contain each panic and report it (M6 6.3). `faults.ping` answers; the `marker_text` build
//! turns `Marker.n` into text, so a reload onto it can't migrate stored markers.

use concordia_evolve_api::{MethodDesc, Phase, Plugin, RegisterError, Registrar, export_plugin};
use concordia_reflect::Reflect;
use concordia_script_guest::{RunCtx, describe_type, processor};
use serde::{Deserialize, Serialize};

/// Marks entities the exploding system runs on.
#[cfg(not(feature = "marker_text"))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "acme.faults.Marker", default)]
pub struct Marker {
    /// Unused.
    pub n: u32,
}

/// `Marker` with `n` as text: stored numbers can't migrate to it.
#[cfg(feature = "marker_text")]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "acme.faults.Marker", default)]
pub struct Marker {
    /// Unused.
    pub n: String,
}

/// The plugin.
#[derive(Debug, Default)]
pub struct Faults;

impl Plugin for Faults {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        if cfg!(feature = "describe_panic") {
            panic!("deliberate panic in register");
        }
        r.component(describe_type::<Marker>())?;
        r.system(
            processor("acme.faults.explode", Phase::PostPhysics)
                .writes::<Marker>()
                .build(),
        )?;
        r.method(MethodDesc::new("boom", "Panics."), |_, _| {
            panic!("deliberate panic in a method")
        })?;
        r.method(MethodDesc::new("ping", "Answers pong."), |_, _| {
            Ok(serde_json::json!({"pong": true}))
        })
    }

    fn run(&self, system: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        ctx.log("about to panic");
        panic!("deliberate panic in system {system}")
    }
}

export_plugin!(Faults, "acme.faults");
