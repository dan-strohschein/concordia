//! Skinned GLB output (M12 12.0a, R8): skins, inverse binds, clips and a base-colour texture
//! round-trip through `concordia-import-gltf` and play through `concordia-anim`, and the static
//! mesh path keeps its bytes.

use std::path::Path;
use std::sync::Arc;

use concordia_anim::{BoundClip, Skeleton};
use concordia_assets::{
    AssetDb, AssetKind, AssetRef, ChannelPath, ClipData, ImportReport, Interpolation, MeshData,
    SkinData,
};
use concordia_core::id::DeterministicIdGen;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_gen::glb::{
    GlbChannel, GlbClip, GlbJoint, GlbModel, GlbSkin, GlbTexture, write_glb_model,
};
use concordia_import_gltf::GltfImporter;

/// BLAKE3 of `write_glb(mesh)`.
fn static_hash(mesh: &MeshData) -> String {
    let bytes = concordia_gen::glb::write_glb(mesh).unwrap();
    blake3::hash(&bytes).to_hex().to_string()
}

/// A cube whose vertices carry skin attributes (joint `v % 2`, full weight), but no skin.
fn cube_with_skin_attributes() -> MeshData {
    let mut mesh = concordia_assets::shapes::cube([1.0, 2.0, 0.5]);
    let n = mesh.positions.len();
    mesh.joints = (0..n).map(|v| [(v % 2) as u16, 0, 0, 0]).collect();
    mesh.weights = vec![[1.0, 0.0, 0.0, 0.0]; n];
    mesh
}

/// The static writer's bytes, pinned from the code before skins (M12 12.0a).
#[test]
fn write_glb_static_output_is_unchanged() {
    assert_eq!(
        static_hash(&concordia_assets::shapes::cube([1.0, 1.0, 1.0])),
        "f2b891498eb5e685b64dc71462b4f67b8028e75ce15d3604c8c712ac8a3c09cc"
    );
    assert_eq!(
        static_hash(&cube_with_skin_attributes()),
        "4c39a4df51859210b0ca126871fbfe7fd923f07300099f66da6dd678208ddb2b"
    );
}

/// A three-joint chain up +Y (`base`, `mid` rotated a quarter turn about Z, `tip`), its
/// inverse binds from the rest pose.
fn chain() -> GlbSkin {
    let quarter = [
        0.0,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let joints = vec![
        GlbJoint::new("base", None, [0.0, 0.5, 0.0]),
        GlbJoint {
            rotation: quarter,
            ..GlbJoint::new("mid", Some(0), [0.0, 1.0, 0.0])
        },
        GlbJoint::new("tip", Some(1), [0.0, 1.0, 0.0]),
    ];
    GlbSkin::with_rest_inverse_binds(joints).unwrap()
}

/// A box per joint, skinned rigidly to it.
fn chain_mesh() -> MeshData {
    let mut mesh = concordia_assets::shapes::cube([0.2, 3.0, 0.2]);
    let n = mesh.positions.len();
    mesh.joints = (0..n).map(|v| [(v % 3) as u16, 0, 0, 0]).collect();
    mesh.weights = vec![[1.0, 0.0, 0.0, 0.0]; n];
    mesh
}

/// A clip: `mid` turns about X (linear), `base` steps up.
fn wave() -> GlbClip {
    let (s, c) = (0.5f32.sin(), 0.5f32.cos());
    GlbClip {
        name: "wave".to_owned(),
        channels: vec![
            GlbChannel {
                joint: 1,
                path: ChannelPath::Rotation,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 0.5, 1.0],
                values: vec![0.0, 0.0, 0.0, 1.0, s, 0.0, 0.0, c, 0.0, 0.0, 0.0, 1.0],
            },
            GlbChannel {
                joint: 0,
                path: ChannelPath::Translation,
                interpolation: Interpolation::Step,
                times: vec![0.0, 0.25],
                values: vec![0.0, 0.5, 0.0, 0.0, 0.75, 0.0],
            },
        ],
    }
}

/// A 2 × 1 palette: red and blue.
fn palette() -> GlbTexture {
    GlbTexture {
        name: "palette".to_owned(),
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
    }
}

/// Imports `bytes` as `name.glb` into a fresh asset database.
fn import(bytes: &[u8], name: &str) -> (tempfile::TempDir, AssetDb, ImportReport) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(format!("{name}.glb")), bytes).unwrap();
    let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(12))).unwrap();
    db.register(Arc::new(GltfImporter));
    let report = db.import(Path::new(&format!("{name}.glb"))).unwrap();
    (dir, db, report)
}

fn sub(report: &ImportReport, path: &str) -> AssetRef {
    assert!(
        report.sub_assets.contains_key(path),
        "no {path} in {:?}",
        report.sub_assets.keys()
    );
    format!("asset:{}#{path}", report.id).parse().unwrap()
}

/// Joints, inverse binds, keys and the texture come back through `concordia-import-gltf`; the
/// skeleton builds, its rest palette is the identity, and the clip binds and samples.
#[test]
fn write_glb_round_trips_a_skin_and_clip() {
    let (skin, mesh, clip, texture) = (chain(), chain_mesh(), wave(), palette());
    let model = GlbModel {
        mesh: &mesh,
        skin: Some(&skin),
        clips: std::slice::from_ref(&clip),
        base_color: Some(&texture),
    };
    let bytes = write_glb_model(&model).unwrap();
    assert_eq!(bytes, write_glb_model(&model).unwrap(), "deterministic");
    let (_dir, mut db, report) = import(&bytes, "chain");

    let data: SkinData = db.load(&sub(&report, "skin/0"), AssetKind::Skin).unwrap();
    assert_eq!(data.joint_names, ["base", "mid", "tip"]);
    let binds: Vec<[f32; 16]> = skin.joints.iter().map(|j| j.inverse_bind).collect();
    assert_eq!(data.inverse_bind, binds);

    let imported: ClipData = db
        .load(&sub(&report, "clip/wave"), AssetKind::Clip)
        .unwrap();
    assert_eq!(imported.duration, 1.0);
    assert_eq!(imported.channels.len(), 2);
    for (got, want) in imported.channels.iter().zip(&clip.channels) {
        assert_eq!(got.target_name, data.joint_names[want.joint]);
        assert_eq!(
            (got.path, got.interpolation),
            (want.path, want.interpolation)
        );
        assert_eq!((&got.times, &got.values), (&want.times, &want.values));
    }
    assert!(report.sub_assets.contains_key("texture/palette"));
    assert!(report.sub_assets.contains_key("material/palette"));

    let prefab = concordia_import_model::load_prefab_doc(&mut db, &report).unwrap();
    let skeleton = Skeleton::from_skin(&data, &prefab).unwrap();
    assert_eq!(skeleton.len(), 3);
    assert_eq!(skeleton.joints()[2].parent, Some(1));
    let rest = skeleton.rest_pose();
    for k in skeleton.palette(&rest).unwrap() {
        assert!(k.abs_diff_eq(Mat4::IDENTITY, 1e-5), "rest palette {k}");
    }
    let bound = BoundClip::bind(&imported, &skeleton).unwrap();
    assert!(bound.unmatched().is_empty(), "{:?}", bound.unmatched());
    let mut pose = rest.clone();
    bound.sample(0.5, &mut pose).unwrap();
    let want = Quat::from_xyzw(0.5f32.sin(), 0.0, 0.0, 0.5f32.cos());
    assert!(pose.bones[1].rotation.abs_diff_eq(want, 1e-6));
    assert_eq!(pose.bones[0].translation, Vec3::new(0.0, 0.75, 0.0));
}

/// Bad skins and clips are refused with an error naming what's wrong, never a panic.
#[test]
fn write_glb_model_refuses_bad_skins_and_clips() {
    let mesh = chain_mesh();
    let skin = chain();
    let write = |skin: &GlbSkin, clip: GlbClip| {
        write_glb_model(&GlbModel {
            mesh: &mesh,
            skin: Some(skin),
            clips: &[clip],
            base_color: None,
        })
        .unwrap_err()
        .to_string()
    };
    let mut cycle = chain().joints;
    cycle[0].parent = Some(2);
    assert!(
        GlbSkin::with_rest_inverse_binds(cycle)
            .unwrap_err()
            .to_string()
            .contains("parent")
    );
    let mut twins = chain().joints;
    twins[2].name = "base".to_owned();
    assert!(
        GlbSkin::new(twins)
            .unwrap_err()
            .to_string()
            .contains("base")
    );

    let mut bad = wave();
    bad.channels[0].joint = 7;
    assert!(write(&skin, bad).contains("joint"));
    let mut bad = wave();
    bad.channels[0].times = vec![0.0, 1.0, 0.5];
    assert!(write(&skin, bad).contains("times"));
    let mut bad = wave();
    bad.channels[0].values.pop();
    assert!(write(&skin, bad).contains("values"));
    let mut bad = wave();
    bad.channels[0].path = ChannelPath::Weights;
    assert!(write(&skin, bad).contains("Weights"));

    let mut stray = chain_mesh();
    stray.joints[0] = [3, 0, 0, 0];
    let err = write_glb_model(&GlbModel {
        mesh: &stray,
        skin: Some(&skin),
        clips: &[],
        base_color: None,
    })
    .unwrap_err()
    .to_string();
    assert!(err.contains("joint"), "{err}");
}
