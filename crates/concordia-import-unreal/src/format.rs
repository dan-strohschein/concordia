//! The `unreal` import format: an `.ixbundle` folder → an interchange document.

use std::path::Path;
use std::sync::Arc;

use std::collections::BTreeMap;

use concordia_import_model::OutlineReader;
use concordia_interchange::license::{LicenseFinding, LicenseScan};
use concordia_interchange::{
    CURRENT_VERSION, ImportReport, IxCoordSys, IxDocument, IxError, IxFormat, IxPhysicsSettings,
    IxSource, ReportCategory, Severity,
};

use crate::bundle::Bundle;
use crate::component::LAYER_NAMES;
use crate::level::{Cx, map_level};
use crate::report::At;

/// Reads Unreal bundles for `import.*` and `concordia import unreal`.
#[derive(Clone)]
pub struct UnrealFormat {
    outlines: Vec<Arc<dyn OutlineReader>>,
}

impl std::fmt::Debug for UnrealFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnrealFormat")
            .field("outlines", &self.outlines.len())
            .finish()
    }
}

impl UnrealFormat {
    /// The format; `outlines` read the bundle's GLBs (mesh and material sub-asset names).
    pub fn new(outlines: Vec<Arc<dyn OutlineReader>>) -> Self {
        Self { outlines }
    }

    /// Maps an opened bundle.
    pub fn map(&self, bundle: &Bundle) -> Result<IxDocument, IxError> {
        let sys = bundle.manifest.coordinate_system;
        let mut cx = Cx::new(bundle, &self.outlines, &sys).map_err(|problem| IxError::Invalid {
            at: "bundle.json glb_from_unreal".into(),
            problem,
        })?;
        let mut scenes = Vec::new();
        for level in &bundle.levels {
            if level.document.coordinate_system != sys {
                return Err(IxError::Invalid {
                    at: level.entry.file.clone(),
                    problem: "the level's coordinate system differs from the bundle's".into(),
                });
            }
            cx.level_file = level.entry.file.clone();
            scenes.extend(map_level(&level.document, &mut cx));
        }
        report_skipped(bundle, &mut cx);
        Ok(document(bundle, sys, scenes, cx))
    }
}

impl IxFormat for UnrealFormat {
    fn name(&self) -> &'static str {
        "unreal"
    }

    fn describe(&self) -> &'static str {
        "an Unreal Engine bundle (.ixbundle) written by the ConcordiaExporter plugin"
    }

    fn read(&self, source: &Path) -> Result<IxDocument, IxError> {
        let bundle = Bundle::open(source)?;
        self.map(&bundle)
    }

    fn license_evidence(
        &self,
        source: &Path,
        scan: &LicenseScan,
    ) -> Result<Vec<LicenseFinding>, IxError> {
        let bundle = Bundle::open(source)?;
        Ok(crate::license::evidence(&bundle.manifest, scan))
    }
}

/// What the exporter skipped, one entry each (nothing disappears silently).
fn report_skipped(bundle: &Bundle, cx: &mut Cx<'_>) {
    for s in &bundle.manifest.skipped {
        cx.report.add(
            Severity::Info,
            ReportCategory::Asset,
            &At::new("bundle.json", &format!("unreal:{}", s.object_path)),
            "skipped",
            format!("the exporter skipped {}: {}", s.object_path, s.reason),
        );
    }
}

fn document(
    bundle: &Bundle,
    sys: IxCoordSys,
    scenes: Vec<concordia_interchange::IxScene>,
    cx: Cx<'_>,
) -> IxDocument {
    let mut assets = BTreeMap::new();
    for level in &bundle.levels {
        for a in &level.document.assets {
            assets
                .entry(a.id.as_str().to_owned())
                .or_insert_with(|| a.clone());
        }
    }
    let mut report = ImportReport::default();
    for e in cx.report.entries {
        report.push(e);
    }
    report.finish();
    IxDocument {
        schema_version: CURRENT_VERSION.to_owned(),
        source: IxSource::Unreal {
            engine_version: bundle.manifest.engine_version.clone(),
        },
        coordinate_system: sys,
        assets: assets.into_values().collect(),
        textures: cx.textures.textures.into_values().collect(),
        materials: cx.materials.into_values().collect(),
        meshes: Vec::new(),
        skeletons: Vec::new(),
        animations: Vec::new(),
        anim_controllers: Vec::new(),
        anim_graphs: Vec::new(),
        rigs: Vec::new(),
        prefabs: Vec::new(),
        scenes,
        physics: IxPhysicsSettings {
            layer_names: LAYER_NAMES.iter().map(|n| (*n).to_owned()).collect(),
            materials: cx.physics_materials.into_values().collect(),
            ..IxPhysicsSettings::default()
        },
        scripts: cx.scripts.into_values().collect(),
        traces: Vec::new(),
        input: Vec::new(),
        ui: None,
        inventory: Vec::new(),
        audio_buses: Vec::new(),
        ui_themes: Vec::new(),
        data: Vec::new(),
        effects: Vec::new(),
        baked_textures: Vec::new(),
        report,
    }
}
