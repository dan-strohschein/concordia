//! A gameplay module that shows one effect, from a constant description or one built at run time.
//! `tests/code.rs` links it and copies this file into its game as the module's source.

use concordia_reflect::Reflect;
use concordia_script_guest::scene::Transform;
use concordia_script_guest::vfx::VfxEffect;
use concordia_script_guest::{Module, ModuleDesc, Phase, RunCtx, describe_type, processor};
use serde::{Deserialize, Serialize};

/// The effect this script describes by a constant.
const SPARKS: &str = r#"Effect(version: 1, emitters: { "sparks": Emitter(capacity: 256,
    bounds: (min: (-3.0, -3.0, -3.0), max: (3.0, 3.0, 3.0)),
    spawn: [Rate(per_second: Lit(F32(120.0)))],
    spawn_stack: [
        (module: "builtin:vfx-module/spawn_sphere", args: { "radius": Lit(F32(0.5)) }),
        (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(0.5)), "longest": Lit(F32(0.5)) }),
    ],
    update_stack: [(module: "builtin:vfx-module/kill_by_age", args: {})],
    renderers: [Sprite(material: "asset:0193c1d4-0000-7000-8000-000000000001", blend: Additive, lighting: Unlit, facing: Camera, sort: None)]) })"#;

/// Which effect to show, once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "fx.Show", default)]
pub struct Show {
    /// Build the description at run time instead of using the constant.
    pub built: bool,
    /// Shown already.
    pub done: bool,
}

/// The module.
pub struct FxModule;

impl Module for FxModule {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "fx".into(),
            version: 1,
            components: vec![describe_type::<Show>()],
            processors: vec![
                processor("fx.show", Phase::PrePhysics)
                    .writes::<Show>()
                    .build(),
            ],
            ..Default::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let mut shows: Vec<Show> = ctx.read()?;
        for show in shows.iter_mut().filter(|s| !s.done) {
            show.done = true;
            let effect = match show.built {
                true => ctx.create_effect(&built())?,
                false => ctx.create_effect(SPARKS)?,
            };
            ctx.spawn_effect(&VfxEffect::new(effect), Transform::default())?;
        }
        ctx.write(&shows)
    }
}

/// A description with another module stack than the constant's, which no cook can see.
fn built() -> String {
    let drag = ["builtin:vfx-module", "drag"].join("/");
    let update = format!("update_stack: [(module: \"{drag}\", args: {{}}),");
    SPARKS.replace("update_stack: [", &update)
}
