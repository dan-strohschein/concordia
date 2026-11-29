//! Garment panels (M8 8.11b): a cape or skirt made by the `mesh` provider, skinned to a wearer's
//! joints by name. The wearer here is made by hand: five joints, and a bind mesh that is Z-up at
//! 1:100 (as the fixture mannequin's is), so the panel must be mapped back from model space.

use concordia_assets::MeshData;
use concordia_core::math::{Mat3, Mat4, Quat, Vec3};
use concordia_gen::mesh::{ClothPanel, MeshRequest, PanelForm, build, cloth_panel};
use concordia_gen::skin::{SkinJoint, Skins, WearerSkin};
use concordia_gen::{ContentProvider, GenContext, GenError};

const SKIN: &str = "asset:01a20103-5d67-756e-88d8-b68de978aece#skin/0";

/// Joint names and their places at bind time (model space, metres).
const JOINTS: [(&str, [f32; 3]); 5] = [
    ("pelvis", [0.0, 1.0, 0.0]),
    ("spine", [0.0, 1.2, 0.0]),
    ("chest", [0.0, 1.4, 0.0]),
    ("shoulder.L", [0.2, 1.5, 0.0]),
    ("shoulder.R", [-0.2, 1.5, 0.0]),
];

/// The bind mesh's model matrix: centimetres, Z up.
fn mesh_matrix() -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::splat(0.01),
        Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        Vec3::ZERO,
    )
}

/// The hand-made wearer, its joints in `order`.
fn wearer(order: &[usize]) -> WearerSkin {
    WearerSkin {
        joints: order
            .iter()
            .map(|&i| SkinJoint {
                name: JOINTS[i].0.to_owned(),
                bind: Mat4::from_translation(Vec3::from(JOINTS[i].1)).to_cols_array(),
            })
            .collect(),
        mesh: mesh_matrix().to_cols_array(),
        source: Some(("assets/models/wearer.fbx".into(), "ab".repeat(32))),
    }
}

fn skin() -> WearerSkin {
    wearer(&[0, 1, 2, 3, 4])
}

fn cape() -> ClothPanel {
    ClothPanel {
        skin: SKIN.into(),
        joints: vec!["shoulder.L".into(), "shoulder.R".into(), "chest".into()],
        form: PanelForm::Cape {
            width: 0.5,
            length: 1.0,
            flare: 0.2,
        },
        segments: [8, 10],
        offset: [0.0, 0.05, -0.15],
    }
}

fn skirt() -> ClothPanel {
    ClothPanel {
        skin: SKIN.into(),
        joints: vec!["pelvis".into()],
        form: PanelForm::Skirt {
            top: 0.18,
            hem: 0.3,
            length: 0.5,
        },
        segments: [16, 6],
        offset: [0.0, 0.1, 0.0],
    }
}

/// A change to a panel.
type Edit = fn(&mut ClothPanel);

/// The mesh's positions and normals in model space.
fn in_model(m: &MeshData) -> (Vec<Vec3>, Vec<Vec3>) {
    let to_model = mesh_matrix();
    let normal = Mat3::from_mat4(to_model).inverse().transpose();
    let p = m
        .positions
        .iter()
        .map(|p| to_model.transform_point3(Vec3::from(*p)))
        .collect();
    let n = m
        .normals
        .iter()
        .map(|n| (normal * Vec3::from(*n)).normalize())
        .collect();
    (p, n)
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-4
}

/// Each triangle's face normal in model space.
fn faces(m: &MeshData, p: &[Vec3]) -> Vec<Vec3> {
    m.indices
        .chunks(3)
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| p[i as usize]);
            (b - a).cross(c - a).normalize()
        })
        .collect()
}

/// A cape is a grid of (8 + 1) × (10 + 1) vertices, 160 triangles: its top row centred at the
/// joints' mean plus the offset, 0.5 m across, its hem 1 m down and 0.2 m further back; every
/// face and normal turns away from the wearer (−z, tipped up by the flare); UVs span 0–1.
#[test]
fn a_cape_hangs_behind_its_joints() {
    let m = cloth_panel(&cape(), &skin()).unwrap();
    assert_eq!(m.positions.len(), 9 * 11);
    assert_eq!(m.indices.len(), 3 * 2 * 8 * 10);
    let (p, n) = in_model(&m);
    let mean = (Vec3::from(JOINTS[2].1) + Vec3::from(JOINTS[3].1) + Vec3::from(JOINTS[4].1)) / 3.0;
    let top = mean + Vec3::new(0.0, 0.05, -0.15);
    assert!(near(p[0], top + Vec3::new(-0.25, 0.0, 0.0)), "{}", p[0]);
    assert!(near(p[8], top + Vec3::new(0.25, 0.0, 0.0)), "{}", p[8]);
    let hem = top + Vec3::new(0.0, -1.0, -0.2);
    assert!(near(p[10 * 9 + 4], hem), "{}", p[10 * 9 + 4]);
    let away = Vec3::new(0.0, 0.2, -1.0).normalize();
    for (i, v) in n.iter().enumerate() {
        assert!(v.distance(away) < 1e-4, "normal {i}: {v}");
    }
    for f in faces(&m, &p) {
        assert!(f.distance(away) < 1e-4, "face {f}");
    }
    let (lo, hi) = m.uv0.iter().fold(([1f32; 2], [0f32; 2]), |(lo, hi), uv| {
        (
            [lo[0].min(uv[0]), lo[1].min(uv[1])],
            [hi[0].max(uv[0]), hi[1].max(uv[1])],
        )
    });
    assert_eq!((lo, hi), ([0.0, 0.0], [1.0, 1.0]));
    assert_eq!(m.tangents.len(), m.positions.len());
}

/// A skirt is (16 + 1) × (6 + 1) vertices around the joints (its seam column on the first), its
/// waist 0.18 m and hem 0.3 m from the axis, 0.5 m down; every face and normal turns outward.
#[test]
fn a_skirt_rings_its_joints() {
    let m = cloth_panel(&skirt(), &skin()).unwrap();
    assert_eq!(m.positions.len(), 17 * 7);
    assert_eq!(m.indices.len(), 3 * 2 * 16 * 6);
    let (p, n) = in_model(&m);
    let centre = Vec3::from(JOINTS[0].1) + Vec3::new(0.0, 0.1, 0.0);
    for row in 0..7 {
        let want = 0.18 + (0.3 - 0.18) * row as f32 / 6.0;
        let y = centre.y - 0.5 * row as f32 / 6.0;
        for col in 0..17 {
            let v = p[row * 17 + col];
            let r = Vec3::new(v.x - centre.x, 0.0, v.z - centre.z).length();
            assert!((r - want).abs() < 1e-4, "row {row} col {col}: radius {r}");
            assert!(
                (v.y - y).abs() < 1e-4,
                "row {row} col {col}: height {}",
                v.y
            );
        }
        assert_eq!(
            m.positions[row * 17],
            m.positions[row * 17 + 16],
            "seam {row}"
        );
    }
    for (i, v) in n.iter().enumerate() {
        let out = Vec3::new(p[i].x - centre.x, 0.0, p[i].z - centre.z).normalize();
        assert!(v.dot(out) > 0.9, "normal {i}: {v} against {out}");
    }
    for (t, f) in m.indices.chunks(3).zip(faces(&m, &p)) {
        let c = (p[t[0] as usize] + p[t[1] as usize] + p[t[2] as usize]) / 3.0;
        let out = Vec3::new(c.x - centre.x, 0.0, c.z - centre.z).normalize();
        assert!(f.dot(out) > 0.9, "face {t:?}: {f}");
    }
}

/// Every vertex weighs only the panel's joints (by their skin indices), its weights are
/// non-negative and sum to 1, and a vertex nearer one joint weighs it more.
#[test]
fn panel_weights_sum_to_one_on_its_joints() {
    for panel in [cape(), skirt()] {
        let s = skin();
        let m = cloth_panel(&panel, &s).unwrap();
        assert_eq!(m.joints.len(), m.positions.len());
        assert_eq!(m.weights.len(), m.positions.len());
        let named: Vec<u16> = panel
            .joints
            .iter()
            .map(|j| s.index_of(j).unwrap() as u16)
            .collect();
        for (i, (j, w)) in m.joints.iter().zip(&m.weights).enumerate() {
            let sum: f32 = w.iter().sum();
            assert!((sum - 1.0).abs() < 1e-6, "vertex {i}: {w:?} sums to {sum}");
            for (joint, weight) in j.iter().zip(w) {
                assert!(*weight >= 0.0, "vertex {i}: {w:?}");
                if *weight > 0.0 {
                    assert!(named.contains(joint), "vertex {i} weighs joint {joint}");
                }
            }
        }
    }
    let s = skin();
    let m = cloth_panel(&cape(), &s).unwrap();
    let weight_of = |v: usize, joint: &str| {
        let index = s.index_of(joint).unwrap() as u16;
        (0..4)
            .filter(|&k| m.joints[v][k] == index)
            .map(|k| m.weights[v][k])
            .sum::<f32>()
    };
    // The top row's ends: +x is nearer the left shoulder, −x the right.
    assert!(weight_of(8, "shoulder.L") > weight_of(8, "shoulder.R"));
    assert!(weight_of(0, "shoulder.R") > weight_of(0, "shoulder.L"));
}

/// Joints are found by name: the same panel on a skin with its joints in another order has the
/// same weights on the moved indices; an unknown joint, a missing skin and bad fields are errors
/// naming their field.
#[test]
fn panels_bind_joints_by_name() {
    let a = cloth_panel(&cape(), &skin()).unwrap();
    let order = [4, 2, 0, 3, 1];
    let b = cloth_panel(&cape(), &wearer(&order)).unwrap();
    assert_eq!(a.positions, b.positions);
    assert_eq!(a.weights, b.weights);
    for (ja, jb) in a.joints.iter().zip(&b.joints) {
        for k in 0..4 {
            if a.weights[0][k] > 0.0 {
                let name = JOINTS[ja[k] as usize].0;
                assert_eq!(JOINTS[order[jb[k] as usize]].0, name);
            }
        }
    }
    let field = |panel: ClothPanel| match cloth_panel(&panel, &skin()) {
        Err(GenError::Invalid { field, reason }) => (field, reason),
        other => panic!("{panel:?}: {other:?}"),
    };
    let mut unknown = cape();
    unknown.joints.push("tail".into());
    let (f, reason) = field(unknown);
    assert_eq!(f, "joints");
    assert!(
        reason.contains("tail") && reason.contains("chest"),
        "{reason}"
    );
    let with = |f: fn(&mut ClothPanel)| {
        let mut p = cape();
        f(&mut p);
        p
    };
    let cases: [(Edit, &str); 9] = [
        (|p| p.joints.clear(), "joints"),
        (|p| p.joints = vec!["chest".into(); 2], "joints"),
        (
            |p| {
                p.joints = ["pelvis", "spine", "chest", "shoulder.L", "shoulder.R"]
                    .map(String::from)
                    .to_vec()
            },
            "joints",
        ),
        (|p| p.segments = [0, 4], "segments"),
        (|p| p.segments = [4, 257], "segments"),
        (|p| p.offset = [f32::NAN, 0.0, 0.0], "offset"),
        (
            |p| {
                p.form = PanelForm::Cape {
                    width: 0.0,
                    length: 1.0,
                    flare: 0.0,
                }
            },
            "form",
        ),
        (
            |p| {
                p.form = PanelForm::Cape {
                    width: 1.0,
                    length: 1.0,
                    flare: f32::INFINITY,
                }
            },
            "form",
        ),
        (
            |p| {
                p.form = PanelForm::Skirt {
                    top: 0.2,
                    hem: 0.3,
                    length: 0.5,
                };
                p.segments = [2, 4]
            },
            "segments",
        ),
    ];
    for (f, want) in cases {
        let panel = with(f);
        assert_eq!(field(panel.clone()).0, want, "{panel:?}");
    }
    assert_eq!(
        field(with(|p| p.form = PanelForm::Skirt {
            top: -0.1,
            hem: 0.3,
            length: 0.5
        }))
        .0,
        "form"
    );
    let request = MeshRequest::ClothPanel(cape());
    match build(&request, 0) {
        Err(GenError::Invalid { field, .. }) => assert_eq!(field, "skin"),
        other => panic!("{other:?}"),
    }
}

/// Through the provider, the same request and skin make the same bytes (pinned, so another
/// platform proves it: no platform maths), with JOINTS_0 and WEIGHTS_0; the request names its
/// skin for the caller to resolve, and the skin's source file is one of the recipe's inputs.
#[test]
fn panels_are_deterministic() {
    let provider = concordia_gen::mesh::MeshProvider;
    let skins = Skins::default().with(SKIN, skin());
    let dir = std::path::Path::new(".");
    let ctx = GenContext {
        project: dir,
        skins: &skins,
    };
    let run = |panel: ClothPanel| {
        let request = serde_json::to_value(MeshRequest::ClothPanel(panel)).unwrap();
        assert_eq!(provider.skins(&request), vec![SKIN.to_owned()]);
        provider.generate(&request, 0, &ctx).unwrap()
    };
    let hash = |g: &concordia_gen::Generated| blake3::hash(&g.bytes).to_hex().to_string();
    let (a, b) = (run(cape()), run(cape()));
    assert_eq!(a.bytes, b.bytes);
    assert_eq!(a.inputs, vec![skin().source.unwrap()]);
    let text = String::from_utf8_lossy(&a.bytes);
    assert!(text.contains("JOINTS_0") && text.contains("WEIGHTS_0"));
    assert_ne!(hash(&run(skirt())), hash(&a));
    assert_eq!(
        hash(&a),
        "37af59ce8f64023e289a74658fa2f4a6d16933906bf860da0eba8a924ca74d03"
    );
    assert_eq!(
        hash(&run(skirt())),
        "a4d73ab375f8d48620a9912f6cbb1952a996f9a751eb4b3f206a98bcbfff5c9d"
    );
    let other = serde_json::to_value(MeshRequest::Box { size: [1.0; 3] }).unwrap();
    assert!(provider.skins(&other).is_empty());
}

/// A project holding the fixture mannequin, with `[assets]`, `[anim]`, `[gen]` and `[cloth]`.
struct Mannequin {
    dir: tempfile::TempDir,
    engine: concordia_api::Engine,
    session: concordia_core::id::SessionId,
}

impl Mannequin {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let manifest = "[assets]\n\n[anim]\n\n[gen]\n\n[cloth]\n";
        std::fs::write(dir.path().join("concordia.toml"), manifest).unwrap();
        let models = dir.path().join("assets/models");
        std::fs::create_dir_all(&models).unwrap();
        let fixture =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/character");
        for name in ["character.fbx", "character.fbx.import.ron"] {
            std::fs::copy(fixture.join(name), models.join(name)).unwrap();
        }
        let project = concordia_app::Project::load(dir.path()).unwrap();
        let mut config = concordia_api::EngineConfig::new(dir.path());
        config.modules = project.modules().unwrap();
        let mut engine = concordia_api::Engine::new(config).unwrap();
        let session = engine.open_session();
        Self {
            dir,
            engine,
            session,
        }
    }

    fn call(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }
}

/// On the fixture mannequin, through the Engine API: `gen.run` makes a cape skinned to its
/// `chest` (the skin's own index for it) as an imported skinned mesh that `cloth.create`
/// accepts; the sidecar's recipe folds in the model's bytes; `gen.restore` remakes the deleted
/// file byte for byte; and an unknown joint is refused at `/request`, writing nothing.
#[test]
fn a_panel_on_the_fixture_mannequin_is_generated_and_restored() {
    use serde_json::json;
    let mut rig = Mannequin::new();
    let actor = "agent:tech-artist";
    rig.ok(
        "asset.import",
        json!({"path": "assets/models/character.fbx", "actor": actor}),
    );
    let mut panel = cape();
    panel.joints = vec!["chest".into()];
    let path = "garments/cape.glb";
    let request = serde_json::to_value(MeshRequest::ClothPanel(panel.clone())).unwrap();
    let out = rig.ok(
        "gen.run",
        json!({"provider": "mesh", "request": request, "seed": 0, "path": path, "actor": actor}),
    );
    let sub = out["sub_assets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s.as_str())
        .find(|s| s.starts_with("mesh/"))
        .unwrap()
        .to_owned();
    let mesh_ref = format!("asset:{}#{sub}", out["id"].as_str().unwrap());
    let (registry, db) = rig
        .engine
        .registry_and_state_mut::<concordia_assets::AssetDb>();
    let db = db.unwrap();
    let skeleton = concordia_anim::load_skeleton(db, registry, &SKIN.parse().unwrap()).unwrap();
    let chest = skeleton.index_of("chest").unwrap() as u16;
    let mesh = db.load_mesh(&mesh_ref.parse().unwrap()).unwrap();
    assert_eq!(mesh.joints.len(), mesh.positions.len());
    for (j, w) in mesh.joints.iter().zip(&mesh.weights) {
        assert_eq!((j[0], w[0]), (chest, 1.0), "{j:?} {w:?}");
    }
    rig.ok(
        "scene.new",
        json!({"path": "scenes/wear.scene.ron", "name": "Wear", "actor": actor}),
    );
    rig.ok(
        "cloth.create",
        json!({"mesh": mesh_ref, "path": "garments/cape.garment.ron", "actor": actor}),
    );
    let file = rig.dir.path().join(path);
    let sidecar =
        concordia_assets::Sidecar::read(&concordia_assets::Sidecar::path_for(&file)).unwrap();
    let recipe = sidecar.provenance.unwrap();
    let bytes = std::fs::read(&file).unwrap();
    let model = std::fs::read(rig.dir.path().join("assets/models/character.fbx")).unwrap();
    let source = (
        "assets/models/character.fbx".to_owned(),
        blake3::hash(&model).to_hex().to_string(),
    );
    let want = concordia_gen::inputs_hash("mesh", 1, &request, 0, &[source]);
    assert_eq!(recipe.inputs_hash, want, "the recipe folds in the model");
    std::fs::remove_file(&file).unwrap();
    let restored = rig.ok("gen.restore", json!({"actor": actor}));
    assert_eq!(restored["restored"], json!([path]), "{restored}");
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    panel.joints = vec!["tail".into()];
    let bad = serde_json::to_value(MeshRequest::ClothPanel(panel)).unwrap();
    let err = rig
        .call(
            "gen.run",
            json!({"provider": "mesh", "request": bad, "path": "garments/bad.glb", "actor": actor}),
        )
        .unwrap_err();
    assert_eq!(err.data.pointer.as_deref(), Some("/request"), "{err:?}");
    assert!(err.message.contains("tail"), "{err:?}");
    assert!(!rig.dir.path().join("garments/bad.glb").exists());
}
