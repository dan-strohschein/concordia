//! Shared fixtures: small interchange documents written by the tests themselves.
#![allow(dead_code, missing_docs)]

use concordia_interchange::*;
use serde_json::json;

pub fn id(s: &str) -> IxId {
    IxId::new(s)
}

pub fn doc() -> IxDocument {
    IxDocument {
        schema_version: CURRENT_VERSION.into(),
        source: IxSource::Other {
            name: "tests".into(),
        },
        coordinate_system: IxCoordSys::ENGINE,
        assets: Vec::new(),
        textures: Vec::new(),
        materials: Vec::new(),
        meshes: Vec::new(),
        skeletons: Vec::new(),
        animations: Vec::new(),
        anim_controllers: Vec::new(),
        anim_graphs: Vec::new(),
        rigs: Vec::new(),
        prefabs: Vec::new(),
        scenes: Vec::new(),
        physics: IxPhysicsSettings::default(),
        scripts: Vec::new(),
        traces: Vec::new(),
        input: Vec::new(),
        ui: None,
        inventory: Vec::new(),
        audio_buses: Vec::new(),
        ui_themes: Vec::new(),
        data: Vec::new(),
        effects: Vec::new(),
        baked_textures: Vec::new(),
        report: ImportReport::default(),
    }
}

pub fn node(node_id: &str, parent: Option<&str>) -> IxNode {
    IxNode {
        id: id(node_id),
        name: node_id.rsplit('/').next().unwrap_or(node_id).to_owned(),
        parent: parent.map(id),
        transform: IxTrs::IDENTITY,
        active: true,
        visible: true,
        tags: Vec::new(),
        layer: None,
        collision: None,
        pickable: true,
        components: Vec::new(),
        prefab_instance: None,
        instance_of: Vec::new(),
    }
}

pub fn at(mut n: IxNode, translation: [f64; 3]) -> IxNode {
    n.transform.translation = translation;
    n
}

pub fn with(mut n: IxNode, c: IxComponent) -> IxNode {
    n.components.push(c);
    n
}

pub fn scene(scene_id: &str, nodes: Vec<IxNode>) -> IxScene {
    IxScene {
        id: id(scene_id),
        name: scene_id.into(),
        nodes,
    }
}

pub fn point_light(lumens: f64) -> IxComponent {
    IxComponent::Light(IxLight {
        kind: IxLightKind::Point { range: 8.0 },
        color: [1.0, 0.9, 0.8],
        intensity: IxLightIntensity {
            value: lumens,
            unit: IxLightUnit::Lumen,
        },
        shadows: false,
        angular_radius: 0.0,
        shadow: None,
        falloff_exponent: None,
        angle_attenuation: None,
        indirect_scale: 1.0,
        specular_scale: 1.0,
        volumetric_scale: 1.0,
    })
}

pub fn unknown(source_type: &str) -> IxComponent {
    IxComponent::Unknown {
        source_type: source_type.into(),
        raw: json!({"amount": 64, "lifetime": 1.5}),
    }
}

pub fn texture_ref(texture: &str) -> IxTextureRef {
    IxTextureRef {
        texture: id(texture),
        uv_set: 0,
        transform: IxUvTransform::IDENTITY,
        channels: concordia_assets::ChannelMap::IDENTITY,
        filter: Default::default(),
    }
}

pub fn pbr() -> IxPbr {
    IxPbr {
        base_color: [0.5, 0.25, 0.125, 1.0],
        metallic: 0.0,
        roughness: 0.75,
        ..IxPbr::default()
    }
}

pub fn material(material_id: &str, model: Option<IxPbr>) -> IxMaterial {
    IxMaterial {
        id: id(material_id),
        name: material_id.into(),
        model,
        fallback: None,
        source_shader: "StandardMaterial3D".into(),
        parent: None,
        from_model: None,
        slang: None,
        instance_parameters: Vec::new(),
    }
}

/// A 2×2 PNG of one color.
pub fn png(rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(2, 2, image::Rgba(rgba))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

pub fn opts(dest: &str, source_root: &std::path::Path) -> LowerOptions {
    LowerOptions::new(dest, source_root, "tests").unwrap()
}

/// The text of planned file `path`.
pub fn text<'p>(plan: &'p ImportPlan, path: &str) -> &'p str {
    let file = plan
        .files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| {
            let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
            panic!("no planned file {path}; planned: {paths:?}")
        });
    match &file.content {
        concordia_interchange::lower::PlannedContent::Text(t) => t,
        other => panic!("{path} is not text: {other:?}"),
    }
}

/// A registry with every component a lowered scene may hold.
pub fn registry() -> concordia_reflect::TypeRegistry {
    let mut reg = concordia_reflect::TypeRegistry::new();
    concordia_scene::builtin::register(&mut reg).unwrap();
    concordia_render_types::register_components(&mut reg).unwrap();
    concordia_api::EngineModule::register_types(
        &concordia_physics::PhysicsModule::new(Default::default()),
        &mut reg,
    )
    .unwrap();
    concordia_assets::register_types(&mut reg).unwrap();
    reg
}

/// A format that records which caches it was offered.
#[derive(Default)]
pub struct Recorder {
    /// The cache each licence scan was offered, in call order.
    pub offered: std::sync::Mutex<Vec<Option<std::path::PathBuf>>>,
}

impl concordia_interchange::IxFormat for Recorder {
    fn name(&self) -> &'static str {
        "recorder"
    }

    fn describe(&self) -> &'static str {
        "records licence scans"
    }

    fn read(&self, _: &std::path::Path) -> Result<IxDocument, concordia_interchange::IxError> {
        Ok(doc())
    }

    fn license_evidence(
        &self,
        _: &std::path::Path,
        scan: &concordia_interchange::license::LicenseScan,
    ) -> Result<Vec<concordia_interchange::license::LicenseFinding>, concordia_interchange::IxError>
    {
        self.offered.lock().unwrap().push(scan.fab_cache.clone());
        Ok(Vec::new())
    }
}
