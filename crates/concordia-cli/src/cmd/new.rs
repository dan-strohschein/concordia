//! `concordia new <dir>`.

use std::path::{Path, PathBuf};

use concordia_core::id::{IdSource, SystemIdGen};
use std::collections::BTreeMap;

use concordia_reflect::DynReflect;
use concordia_scene::{EntityDoc, FORMAT_VERSION, SceneDoc, write_scene};
use serde_json::json;

use crate::Failure;

/// `concordia new` arguments.
#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// Project directory (created if missing).
    dir: PathBuf,
    /// Project name (default: the directory name).
    #[arg(long)]
    name: Option<String>,
    /// Write into a non-empty directory (existing files other than the project files are kept).
    #[arg(long)]
    force: bool,
    /// Leave out Agent Studio (add it later with `concordia studio init`).
    #[arg(long)]
    no_studio: bool,
    /// Only the core engine: no physics, assets, render or Agent Studio.
    #[arg(long)]
    minimal: bool,
}

/// What the project's manifest switches on.
struct Features {
    modules: bool,
    studio: bool,
}

pub(crate) fn run(args: &Args) -> Result<(), Failure> {
    ensure_usable(&args.dir, args.force)?;
    let name = args.name.clone().unwrap_or_else(|| default_name(&args.dir));
    let features = Features {
        modules: !args.minimal,
        studio: !args.minimal && !args.no_studio,
    };
    let write = |relative: &str, text: String| write_file(&args.dir.join(relative), &text);
    write("concordia.toml", manifest(&name, &features))?;
    write("scenes/main.scene.ron", main_scene(&features)?)?;
    if features.modules {
        write(STARTER_MAP, starter_map()?)?;
        for folder in VFX_FOLDERS.iter().chain(&RIG_FOLDERS) {
            let dir = args.dir.join(folder);
            std::fs::create_dir_all(&dir)
                .map_err(|e| Failure::usage(format!("{}: {e}", dir.display())))?;
        }
    }
    if features.modules {
        let at = concordia_evolve::rfc3339_utc(super::plugin::unix_now());
        concordia_app::enable_first_party(&args.dir, &at)
            .map_err(|e| Failure::usage(e.to_string()))?;
    }
    write(
        ".gitignore",
        ".concordia/\n.claude/settings.local.json\n/dist/\n".to_owned(),
    )?;
    write(".mcp.json", mcp_json()?)?;
    if features.studio && !args.dir.join("studio").exists() {
        concordia_studio::init(&args.dir, Path::new("studio"))
            .map_err(|e| Failure::usage(e.to_string()))?;
    }
    if features.studio {
        super::studio::sync(&args.dir, false, false, false)?;
    }
    eprintln!("created project {name:?} in {}", args.dir.display());
    Ok(())
}

fn ensure_usable(dir: &Path, force: bool) -> Result<(), Failure> {
    let non_empty = std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some());
    match non_empty && !force {
        true => Err(Failure::usage(format!(
            "{} is not empty; pass --force to create the project there anyway",
            dir.display()
        ))),
        false => Ok(()),
    }
}

fn default_name(dir: &Path) -> String {
    let absolute = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    absolute
        .file_name()
        .map_or_else(|| "game".to_owned(), |n| n.to_string_lossy().into_owned())
}

fn manifest(name: &str, features: &Features) -> String {
    let name = serde_json::to_string(name).unwrap_or_else(|_| "\"game\"".to_owned());
    let mut text = format!(
        "# Concordia project manifest.\n[project]\nname = {name}\n\n[scene]\nmain = \"scenes/main.scene.ron\"\n\n[sim]\nrate_hz = 60\nseed = 0\n\n[journal]\nsync = true\n"
    );
    if features.modules {
        text.push_str(&format!(
            "\n# Input: actions and their bindings (the starter map clicks to move).\n[input]\nmap = \"{STARTER_MAP}\"\n"
        ));
        text.push_str("\n[physics]\ngravity = [0.0, -9.81, 0.0]\n");
        text.push_str(
            "\n# Navigation: navmeshes from static colliders (NavMeshVolume), nav.build and nav.path.\n[nav]\n",
        );
        text.push_str("\n[assets]\n");
        text.push_str(
            "\n# Animation: skeletons, clips, .animgraph.ron graphs and events (uses the assets module).\n[anim]\n",
        );
        text.push_str(RIG_TABLE);
        text.push_str(
            "\n# Audio: .cue.ron cues, buses and the mixer (offline headless; the default device in concordia run).\n[audio]\n",
        );
        text.push_str(
            "\n# In-game UI: UiRoot trees, .theme.ron themes and fonts, ui.inspect (drawn by the render module).\n[ui]\n",
        );
        text.push_str("\n[render]\n");
        text.push_str(concat!(
            "# Bounced light: Photon (photon, the default; M9), probes around the camera where the\n",
            "# device can't run Photon or when asked (probes, M4 4.8; [render.probes] sizes them: rays,\n",
            "# probes = [32, 8, 32], spacing = 1.5, center for a fixed volume), or none (off).\n",
            "# gi = \"probes\"\n",
            "# Photon's tier: low (probes), medium, high or epic; unset, the device's default (high\n",
            "# with hardware ray tracing, else medium).\n",
            "# gi_tier = \"medium\"\n",
            "# Shadows (M4 4.7): virtual shadow maps (vsm, the default) or cascaded (csm).\n",
            "# shadows = \"csm\"\n",
            "# Edges and detail over frames (M4 4.6): temporal anti-aliasing (own, the default), Apple's\n",
            "# MetalFX (metalfx) or none (off, single still frames); upscale = 1.5 or 2.0 renders smaller.\n",
            "# temporal = \"off\"\n",
            "# [render.vsm]\n",
            "# pool_pages = 4096      # physical pages, 64 KB each\n",
            "# levels = 16            # sun clipmap levels, 8 m wide at level 0\n",
            "# resolution_bias = -1.0 # finer below, coarser above\n",
            "# keep_frames = 60       # frames an unrequested page is kept\n",
            "# cache = true           # keep pages across frames (false: redraw every frame)\n",
            "# max_local_lights = 64  # shadowed spot and point lights per frame\n",
            "# views = 2              # views keeping their own shadow page table (viewports, captures)\n",
        ));
        text.push_str(
            "\n# Gameplay modules: add [[scripts.module]] entries (kind = \"wasm\" or \"native\", path).\n[scripts]\n",
        );
        text.push_str(
            "\n# Replays: replay.record / replay.run, files under tests/replays/.\n[replay]\n",
        );
        text.push_str(
            "\n# Generators: gen.list / gen.run (meshes, sounds, music, textures, Blender scripts).\n[gen]\n",
        );
        text.push_str(
            "\n# Fracture: fracture.generate cuts a mesh into a .breakable.ron recipe; fracture.inspect.\n[fracture]\n",
        );
        text.push_str(
            "\n# Destruction: Breakable entities break in play (destruction.*: strain, crumble, caches).\n[destruction]\n",
        );
        text.push_str(concat!(
            "\n# Cloth: .garment.ron garments worn in play (cloth.*); backend = \"auto\", \"cpu\" or \"gpu\".\n",
            "[cloth]\n",
        ));
        text.push_str(concat!(
            "\n# Particle effects (Sparx): .vfx.ron effects under assets/vfx/, project modules in\n",
            "# assets/vfx/modules/ (<name>.vfxmod.ron beside <name>.slang); vfx.validate checks them.\n",
            "[vfx]\n",
            "# max_catch_up_ticks = 4  # particle steps one rendered frame simulates at most\n",
        ));
        text.push_str(concat!(
            "\n# Networking: standalone until role = \"server\" or \"client\" (or net.session.start);\n",
            "# #[reflect(replicated)] fields and #[reflect(rpc(..))] signals cross the network.\n",
            "[net]\n",
        ));
    }
    if features.studio {
        text.push_str(
            "\n# Agent Studio: studio/team.toml, studio/agents/, studio/tasks/.\n[studio]\n",
        );
    }
    text
}

/// The effect folders a new project starts with (M11 11.11).
const VFX_FOLDERS: [&str; 3] = [
    "assets/vfx/modules",
    "assets/vfx/shaders",
    "assets/vfx/textures",
];

/// The rig folders a new project starts with (M12 12.6b): `.rig.ron` rigs, `.clip.ron` clips
/// and `.poselib.ron` pose libraries.
pub(crate) const RIG_FOLDERS: [&str; 3] =
    ["assets/anim/rigs", "assets/anim/clips", "assets/anim/poses"];

/// The `[rig]` table, with what it does as a comment (it needs `[assets]` and `[anim]`).
const RIG_TABLE: &str = concat!(
    "\n# Rigging: .rig.ron rigs in assets/anim/rigs/ run on characters with a RigInstance, after\n",
    "# their animation (mode Presentation draws only; Simulation poses what gameplay reads).\n",
    "[rig]\n",
);

/// Where new projects keep their input map.
pub(crate) const STARTER_MAP: &str = "input/default.input.ron";

/// The starter input map's text.
pub(crate) fn starter_map() -> Result<String, Failure> {
    concordia_input::InputMap::starter()
        .to_ron()
        .map_err(|e| Failure::usage(e.to_string()))
}

/// The main scene: empty, plus a camera with the engine's defaults (bloom and auto-exposure on,
/// M16 16.8) when the render module is on.
fn main_scene(features: &Features) -> Result<String, Failure> {
    let usage = |e: &dyn std::fmt::Display| Failure::usage(e.to_string());
    let id = SystemIdGen.next_id().map_err(|e| usage(&e))?;
    let entities = match features.modules {
        true => vec![camera_entity().map_err(|e| usage(&e))?],
        false => Vec::new(),
    };
    let doc = SceneDoc {
        format: FORMAT_VERSION,
        id,
        name: "Main".into(),
        entities,
    };
    write_scene(&doc).map_err(|e| usage(&e))
}

/// Where the template's camera stands, looking down at the origin.
const CAMERA_EYE: [f32; 3] = [0.0, 2.0, 6.0];

/// A camera named "Camera" at [`CAMERA_EYE`] looking at the origin, with `Camera::default()`.
fn camera_entity() -> Result<EntityDoc, Box<dyn std::error::Error>> {
    use concordia_core::math::{Quat, Vec3};
    use concordia_scene::builtin::{Name, Transform};
    let eye = Vec3::from_array(CAMERA_EYE);
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, (-eye).normalize());
    let transform = Transform {
        translation: eye,
        rotation,
        scale: Vec3::ONE,
    };
    let components: BTreeMap<String, Box<dyn DynReflect>> = [
        (
            "Name".to_owned(),
            Box::new(Name("Camera".into())) as Box<dyn DynReflect>,
        ),
        ("Transform".to_owned(), Box::new(transform)),
        (
            "Camera".to_owned(),
            Box::new(concordia_render::Camera::default()),
        ),
    ]
    .into();
    Ok(EntityDoc::new(SystemIdGen.next_id()?, components))
}

/// Registers the MCP server as "concordia" for Claude Code: `concordia` on PATH, no user paths.
fn mcp_json() -> Result<String, Failure> {
    let config = json!({ "mcpServers": { "concordia": {
        "command": "concordia",
        "args": ["mcp", "--project", "${CLAUDE_PROJECT_DIR:-.}"]
    } } });
    let mut text =
        serde_json::to_string_pretty(&config).map_err(|e| Failure::usage(e.to_string()))?;
    text.push('\n');
    Ok(text)
}

fn write_file(path: &Path, text: &str) -> Result<(), Failure> {
    let fail = |e: std::io::Error| Failure::usage(format!("{}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    std::fs::write(path, text).map_err(fail)
}
