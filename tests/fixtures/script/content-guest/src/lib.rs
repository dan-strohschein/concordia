//! The content guest module (`content`, M21 21.36): imported content from a script.
//! `content.read` fills each `content.Probe` once: the quest files directly in
//! `res://story/quests` and with its subfolders, every `Text` asset, the first quest's text,
//! the classes of a skill's effect sub-resources, and the error a path outside the project
//! gets.

use concordia_reflect::Reflect;
use concordia_script_guest::{
    AssetQuery, Module, ModuleDesc, Phase, RunCtx, TEXT_CLASS, describe_type, export_module,
    processor,
};
use serde::{Deserialize, Serialize};

/// What the script read.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "content.Probe", default)]
pub struct Probe {
    /// Whether it has read.
    pub done: bool,
    /// File names directly in the quest folder.
    pub quests: Vec<String>,
    /// File names in the quest folder and its subfolders.
    pub all_quests: Vec<String>,
    /// Godot paths of every text asset.
    pub texts: Vec<String>,
    /// The first quest's text.
    pub first: String,
    /// The skill's effects' classes, in order.
    pub effects: Vec<String>,
    /// The skill's power.
    pub power: i64,
    /// Why reading outside the project failed.
    pub outside: String,
}

/// A skill's effect, told apart by its class.
#[derive(Debug, Deserialize)]
#[serde(tag = "$class")]
enum Effect {
    BurnEffect {
        #[allow(dead_code)]
        damage: i64,
    },
    HealEffect {
        #[allow(dead_code)]
        amount: i64,
    },
}

/// The fields the script uses.
#[derive(Debug, Deserialize)]
struct Skill {
    power: i64,
    effects: Vec<Effect>,
}

/// The module.
pub struct ContentProbe;

impl Module for ContentProbe {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "content".into(),
            version: 1,
            components: vec![describe_type::<Probe>()],
            processors: vec![
                processor("content.read", Phase::PrePhysics)
                    .writes::<Probe>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "content.read" => read(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

fn read(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut probes: Vec<Probe> = ctx.read()?;
    for probe in probes.iter_mut().filter(|p| !p.done) {
        fill(ctx, probe)?;
    }
    ctx.write(&probes)
}

fn fill(ctx: &RunCtx<'_>, probe: &mut Probe) -> Result<(), String> {
    let names = |q: &AssetQuery| -> Result<Vec<String>, String> {
        Ok(ctx
            .list_assets(q)?
            .iter()
            .map(|e| e.file_name().to_owned())
            .collect())
    };
    let folder = AssetQuery::in_folder("res://story/quests");
    probe.quests = names(&folder)?;
    probe.all_quests = names(&folder.clone().recursive())?;
    probe.texts = ctx
        .list_assets(&AssetQuery::in_folder("").recursive().of_class(TEXT_CLASS))?
        .iter()
        .map(|e| e.res_path())
        .collect();
    probe.first = ctx.load_text("res://story/quests/a_start.qst")?;
    let skill: Skill = ctx.load_data_as("res://skills/fireball.tres")?;
    probe.power = skill.power;
    probe.effects = skill
        .effects
        .iter()
        .map(|e| match e {
            Effect::BurnEffect { .. } => "BurnEffect".to_owned(),
            Effect::HealEffect { .. } => "HealEffect".to_owned(),
        })
        .collect();
    probe.outside = ctx.load_text("../secret.txt").err().unwrap_or_default();
    probe.done = true;
    Ok(())
}

export_module!(ContentProbe);
