//! The editor and agent tools this crate adds to `concordia-runtime`'s play-time modules (M19
//! 19.1a, ADR-0400 D1): the model importers and import formats, translation, file watching, the
//! import-time Slang check, the path tracer, Agent Studio, generated content and the first-party
//! plugins and packaging.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_api::EngineModule;
use concordia_assets::{AssetsModule, Importer};
use concordia_evolve::{FirstParty, NativeHost};
use concordia_import_fbx::FbxImporter;
use concordia_import_gltf::GltfImporter;
use concordia_import_godot::map::GodotFormat;
use concordia_import_model::OutlineReader;
use concordia_import_obj::ObjImporter;
use concordia_import_unreal::UnrealFormat;
use concordia_interchange::{ImportModule, IxFormat};
use concordia_package::{PackageModule, Packager};
use concordia_playtest::{PlaytestModule, Program};
use concordia_runtime::{AppError, FirstPartyError, ProjectTools, ProjectWith, Stage};
use concordia_studio::StudioModule;

/// The tools every editor, agent and CLI engine has.
#[derive(Debug, Clone, Copy, Default)]
pub struct AppTools;

/// A project with the play-time modules and this crate's tools.
pub type Project = ProjectWith<AppTools>;

impl ProjectTools for AppTools {
    fn importers(&self) -> Vec<Arc<dyn Importer>> {
        model_importers()
    }

    fn extend_assets(
        &self,
        project: &Project,
        assets: AssetsModule,
    ) -> Result<AssetsModule, AppError> {
        let assets = slang_materials(project, assets)?;
        Ok(match project.watch_files {
            true => assets.with_watch(watch_project()),
            false => assets,
        })
    }

    fn extend(
        &self,
        project: &Project,
        stage: Stage<'_>,
        modules: &mut Vec<Arc<dyn EngineModule>>,
    ) -> Result<(), AppError> {
        match stage {
            Stage::Assets => {
                // Imported scripts get full translation units (ADR-0123), and the translate tools.
                modules.push(Arc::new(
                    import_formats()
                        .into_iter()
                        .fold(ImportModule::new(), ImportModule::with_format)
                        .with_settings(project.manifest.import.clone().unwrap_or_default())
                        .with_units(Arc::new(concordia_translate::unit::TranslateUnits)),
                ));
                modules.push(Arc::new(concordia_translate::TranslateModule::new()));
                modules.push(Arc::new(PackageModule::new(packager(&project.root))));
            }
            Stage::Render { device, text } => {
                // Reference renders with the path tracer (ADR-0090, ADR-0101): GPU by default.
                let module = concordia_pathtrace::PathTraceModule::new(Some(Arc::clone(device)))
                    .with_text_layout(Arc::clone(text));
                modules.push(Arc::new(match project.shader_compiler() {
                    Some(compiler) => module.with_shader_compiler(compiler),
                    None => module,
                }));
            }
            Stage::Tools => {
                if project.manifest.net.is_some() {
                    modules.push(Arc::new(PlaytestModule::new(client_program())));
                }
                if let Some(studio) = &project.manifest.studio {
                    modules.push(Arc::new(StudioModule::new(&project.root, &studio.dir)));
                }
                if let Some(gen_config) = &project.manifest.generators {
                    modules.push(Arc::new(concordia_gen::GenModule::new(gen_config)));
                }
            }
        }
        Ok(())
    }

    /// `slangc` behind the project's DDC (19.2); none, logged, without the toolchain.
    fn shader_compiler(
        &self,
        project: &Project,
    ) -> Option<Arc<dyn concordia_shaders::ShaderCompiler>> {
        concordia_shaders::dev_compiler(&project.root.join(".concordia/ddc"))
            .inspect_err(|e| tracing::warn!(target: "concordia::app", error = %e, "no Slang toolchain: shaders won't compile"))
            .ok()
    }

    fn link_plugins(&self, native: NativeHost) -> Result<NativeHost, AppError> {
        Ok(crate::link_first_party(native)?)
    }

    fn first_party(&self) -> Result<FirstParty, AppError> {
        Ok(crate::first_party().map_err(FirstPartyError::from)?)
    }
}

/// With `[render]`, Slang materials compile on import for the project's backend when the Slang
/// toolchain is found (M21 21.14a); otherwise they are checked without compiling.
fn slang_materials(project: &Project, assets: AssetsModule) -> Result<AssetsModule, AppError> {
    if project.manifest.render.is_none() {
        return Ok(assets);
    }
    let backend = project.render_backend()?;
    Ok(match project.shader_compiler() {
        Some(compiler) => {
            let compile =
                concordia_render::slang_material_compiler(compiler, &project.root, backend);
            assets.with_importer(Arc::new(concordia_assets::MaterialImporter::with_compile(
                compile,
            )))
        }
        None => {
            tracing::warn!(target: "concordia::assets", "no Slang toolchain: Slang materials are checked without compiling");
            assets
        }
    })
}

/// How long the file watcher waits for a burst of writes (an editor's save) to settle.
const WATCH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(150);

/// `concordia-watch`'s watcher as the asset database's change source.
struct WatchedChanges(concordia_watch::FileWatcher);

impl concordia_assets::FileChanges for WatchedChanges {
    fn drain(&mut self) -> Vec<PathBuf> {
        self.0.try_iter().map(|c| c.path).collect()
    }
}

/// The asset database's watcher: the project root, debounced, without build output or the DDC.
fn watch_project() -> concordia_assets::WatchFactory {
    Arc::new(|root: &Path| {
        concordia_watch::FileWatcher::new(
            root,
            WATCH_DEBOUNCE,
            &concordia_watch::FileWatcher::DEFAULT_IGNORES,
        )
        .map(|w| Box::new(WatchedChanges(w)) as Box<dyn concordia_assets::FileChanges>)
        .map_err(|e| e.to_string())
    })
}

/// The `concordia` a play-test runs its clients with: this one, or an engine checkout's build.
fn client_program() -> Program {
    let checkout = concordia_package::engine_checkout(None).ok();
    let builds = checkout.map(|dir| ["release", "debug"].map(|b| dir.join("target").join(b)));
    Program::with_builds(builds.into_iter().flatten().collect())
}

/// Packages the project at `root` (M19 19.9), its assets opened with every importer: what
/// `concordia package`, `package.build` and the editor's Export all run.
pub fn packager(root: &Path) -> Packager {
    let project = root.to_path_buf();
    Packager::new(
        root,
        Arc::new(move || {
            let db = Project::load(&project)
                .and_then(|p| p.asset_db())
                .map_err(|e| e.to_string())?;
            db.ok_or_else(|| "packaging needs an [assets] section in concordia.toml".to_owned())
        }),
    )
}

/// The model importers every project registers (glTF, FBX, OBJ), beside the built-in image and material ones.
pub fn model_importers() -> Vec<Arc<dyn Importer>> {
    vec![
        Arc::new(GltfImporter),
        Arc::new(FbxImporter),
        Arc::new(ObjImporter),
    ]
}

/// Every importer `[assets]` registers beside the built-in ones: models, audio and UI.
pub fn asset_importers() -> Vec<Arc<dyn Importer>> {
    model_importers()
        .into_iter()
        .chain(concordia_runtime::play_importers())
        .collect()
}

/// The source formats `import.*` and `concordia import` read beside the built-in interchange
/// document: Godot (M5 5.4) and Unreal bundles (M5 5.11), with the model importers reading
/// their models.
pub fn import_formats() -> Vec<Arc<dyn IxFormat>> {
    let outlines: Vec<Arc<dyn OutlineReader>> = vec![
        Arc::new(GltfImporter),
        Arc::new(FbxImporter),
        Arc::new(ObjImporter),
    ];
    let mut formats: Vec<Arc<dyn IxFormat>> = Vec::new();
    match GodotFormat::new(outlines.clone()) {
        Ok(godot) => formats.push(Arc::new(godot)),
        Err(e) => tracing::error!("the godot import format is unavailable: {e}"),
    }
    formats.push(Arc::new(UnrealFormat::new(outlines)));
    formats
}
