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

/// What one boundary case changes, from the valid chain, wave and palette.
struct Case {
    name: &'static str,
    /// The error names this.
    names: &'static str,
    mesh: Option<MeshData>,
    skin: Option<Option<GlbSkin>>,
    clips: Option<Vec<GlbClip>>,
    texture: Option<GlbTexture>,
}

impl Case {
    fn new(name: &'static str, names: &'static str) -> Self {
        Self {
            name,
            names,
            mesh: None,
            skin: None,
            clips: None,
            texture: None,
        }
    }
}

/// `wave` with `edit` applied to its first channel.
fn wave_with(edit: impl FnOnce(&mut GlbChannel)) -> Vec<GlbClip> {
    let mut clip = wave();
    edit(&mut clip.channels[0]);
    vec![clip]
}

/// An unvalidated skin: the chain with `edit` applied to its joints.
fn chain_with(edit: impl FnOnce(&mut Vec<GlbJoint>)) -> GlbSkin {
    let mut skin = chain();
    edit(&mut skin.joints);
    skin
}

/// Every rule of `write_glb_model`, broken at its boundary, one case each: the write fails with
/// an error naming what's wrong (the valid model writes, so each failure is the case's own).
#[test]
fn write_glb_model_refuses_each_rule_broken_at_its_boundary() {
    let index_at_n = {
        let mut m = chain_mesh();
        m.indices[0] = m.positions.len() as u32;
        m
    };
    let no_weights = {
        let mut m = chain_mesh();
        m.weights.clear();
        m
    };
    let no_joints = {
        let mut m = chain_mesh();
        m.joints.clear();
        m
    };
    let cases = vec![
        Case {
            mesh: Some(index_at_n),
            ..Case::new("index equal to the vertex count", "line up")
        },
        Case {
            mesh: Some(no_weights),
            ..Case::new("skinned mesh without weights", "joints and weights")
        },
        Case {
            mesh: Some(no_joints),
            ..Case::new("skinned mesh without joints", "joints and weights")
        },
        Case {
            skin: Some(None),
            ..Case::new("clips without a skin", "need a skin")
        },
        Case {
            texture: Some(GlbTexture {
                rgba: vec![0; 7],
                ..palette()
            }),
            ..Case::new("texture a byte short", "7 bytes for 2 × 1 pixels")
        },
        Case {
            clips: Some(wave_with(|c| c.times = vec![0.0, 0.5, 0.5])),
            ..Case::new("equal key times", "times")
        },
        Case {
            clips: Some(wave_with(|c| {
                c.times = vec![-0.001, 0.5, 1.0];
            })),
            ..Case::new("a negative key time", "times")
        },
        Case {
            clips: Some(wave_with(|c| {
                c.times.clear();
                c.values.clear();
            })),
            ..Case::new("no keys", "times")
        },
        Case {
            clips: Some(wave_with(|c| c.values[5] = f32::NAN)),
            ..Case::new("a NaN value", "values")
        },
        Case {
            clips: Some(wave_with(|c| c.joint = 3)),
            ..Case::new(
                "joint index equal to the joint count",
                "joint 3 of a 3-joint skin",
            )
        },
        Case {
            clips: Some(wave_with(|c| c.interpolation = Interpolation::CubicSpline)),
            ..Case::new("a cubic spline with one value per key", "values")
        },
        Case {
            clips: Some(vec![wave(), wave()]),
            ..Case::new("a repeated clip name", "repeated")
        },
        Case {
            clips: Some(vec![GlbClip {
                name: "empty".to_owned(),
                channels: Vec::new(),
            }]),
            ..Case::new("a clip with no channels", "no channels")
        },
        Case {
            skin: Some(Some(GlbSkin { joints: Vec::new() })),
            ..Case::new("an empty skin", "0 joints")
        },
        Case {
            skin: Some(Some(chain_with(|j| j[0].parent = Some(0)))),
            ..Case::new("a joint its own parent", "parent")
        },
        Case {
            skin: Some(Some(chain_with(|j| j[1].name = "mesh".to_owned()))),
            ..Case::new("a joint named like the mesh node", "mesh node")
        },
        Case {
            skin: Some(Some(chain_with(|j| j[1].rotation = [0.0, 0.0, 0.0, 2.0]))),
            ..Case::new("a non-unit rotation", "unit rotation")
        },
        Case {
            skin: Some(Some(chain_with(|j| j[1].scale = [1.0, 0.0, 1.0]))),
            ..Case::new("a zero scale", "zero scale")
        },
        Case {
            skin: Some(Some(chain_with(|j| j[2].inverse_bind[13] = f32::INFINITY))),
            ..Case::new("a non-finite inverse bind", "finite")
        },
    ];
    let (mesh, skin, clips, texture) = (chain_mesh(), chain(), vec![wave()], palette());
    let valid = GlbModel {
        mesh: &mesh,
        skin: Some(&skin),
        clips: &clips,
        base_color: Some(&texture),
    };
    write_glb_model(&valid).expect("the unbroken model writes");
    for case in &cases {
        let model = GlbModel {
            mesh: case.mesh.as_ref().unwrap_or(&mesh),
            skin: case.skin.as_ref().map_or(Some(&skin), Option::as_ref),
            clips: case.clips.as_deref().unwrap_or(&clips),
            base_color: Some(case.texture.as_ref().unwrap_or(&texture)),
        };
        let err = write_glb_model(&model)
            .map(|_| ())
            .expect_err(case.name)
            .to_string();
        assert!(err.contains(case.names), "{}: {err}", case.name);
    }
}

/// The joint-count limit sits exactly at 65,535 (`u16` joint indices).
#[test]
fn write_glb_skin_holds_at_most_65535_joints() {
    let joints = |n: usize| -> Vec<GlbJoint> {
        (0..n)
            .map(|i| GlbJoint::new(&format!("j{i}"), None, [0.0; 3]))
            .collect()
    };
    assert!(GlbSkin::new(joints(65_535)).is_ok());
    let err = GlbSkin::new(joints(65_536)).unwrap_err().to_string();
    assert!(err.contains("65536 joints"), "{err}");
    let near_unit = GlbJoint {
        rotation: [0.0, 0.0, 0.0, 1.00005],
        ..GlbJoint::new("near", None, [0.0; 3])
    };
    assert!(GlbSkin::new(vec![near_unit]).is_ok(), "within 1e-4 of unit");
}

/// Scale channels and cubic-spline rotations (in-tangent, value, out-tangent per key) come back
/// through the importer with their paths, interpolation and values.
#[test]
fn write_glb_round_trips_cubic_spline_and_scale_channels() {
    let (skin, mesh) = (chain(), chain_mesh());
    let rest = [0.0, 0.0, 0.0, 1.0];
    let (s, c) = (0.25f32.sin(), 0.25f32.cos());
    let clip = GlbClip {
        name: "pulse".to_owned(),
        channels: vec![
            GlbChannel {
                joint: 2,
                path: ChannelPath::Scale,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 0.5],
                values: vec![1.0, 1.0, 1.0, 1.5, 0.5, 1.25],
            },
            GlbChannel {
                joint: 1,
                path: ChannelPath::Rotation,
                interpolation: Interpolation::CubicSpline,
                times: vec![0.0, 0.5],
                values: [
                    [0.0; 4],
                    rest,
                    [0.1, 0.0, 0.0, 0.0],
                    [0.2, 0.0, 0.0, 0.0],
                    [s, 0.0, 0.0, c],
                    [0.0; 4],
                ]
                .concat(),
            },
        ],
    };
    let bytes = write_glb_model(&GlbModel {
        mesh: &mesh,
        skin: Some(&skin),
        clips: std::slice::from_ref(&clip),
        base_color: None,
    })
    .unwrap();
    let (_dir, mut db, report) = import(&bytes, "pulse");
    let imported: ClipData = db
        .load(&sub(&report, "clip/pulse"), AssetKind::Clip)
        .unwrap();
    assert_eq!(imported.channels.len(), 2);
    for (got, want) in imported.channels.iter().zip(&clip.channels) {
        assert_eq!(got.target_name, ["base", "mid", "tip"][want.joint]);
        assert_eq!(
            (got.path, got.interpolation),
            (want.path, want.interpolation)
        );
        assert_eq!((&got.times, &got.values), (&want.times, &want.values));
    }
}

/// The GLB's JSON and its binary chunk.
fn chunks(bytes: &[u8]) -> (serde_json::Value, &[u8]) {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(word(8), bytes.len(), "the header's total length");
    let json_len = word(12);
    assert_eq!(&bytes[16..20], b"JSON");
    let bin_at = 20 + json_len;
    let bin_len = word(bin_at);
    assert_eq!(&bytes[bin_at + 4..bin_at + 8], b"BIN\0");
    assert_eq!(bin_at + 8 + bin_len, bytes.len());
    assert!(
        json_len.is_multiple_of(4) && bin_len.is_multiple_of(4),
        "chunk lengths {json_len} and {bin_len} must be multiples of 4"
    );
    let json = serde_json::from_slice(&bytes[20..bin_at]).unwrap();
    (json, &bytes[bin_at + 8..])
}

/// The glTF rules the importer doesn't check: chunks and buffer views 4-byte aligned (an odd
/// PNG first, then the skin; and a PNG last), key-time accessors with min and max, nearest
/// sampling, and the mesh node a scene root beside the root joints.
#[test]
fn write_glb_bytes_follow_the_gltf_layout_rules() {
    let (skin, mesh, clip) = (chain(), chain_mesh(), wave());
    // A 3 × 1 palette, whose PNG length isn't a multiple of 4 (checked below).
    let texture = GlbTexture {
        name: "odd".to_owned(),
        width: 3,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255],
    };
    let full = write_glb_model(&GlbModel {
        mesh: &mesh,
        skin: Some(&skin),
        clips: std::slice::from_ref(&clip),
        base_color: Some(&texture),
    })
    .unwrap();
    let last = write_glb_model(&GlbModel {
        base_color: Some(&texture),
        ..GlbModel::mesh(&mesh)
    })
    .unwrap();
    for bytes in [&full, &last] {
        let (json, bin) = chunks(bytes);
        assert_eq!(json["buffers"][0]["byteLength"], bin.len());
        for view in json["bufferViews"].as_array().unwrap() {
            let offset = view["byteOffset"].as_u64().unwrap();
            assert!(offset.is_multiple_of(4), "view at {offset}: {view}");
        }
        let png = &json["bufferViews"][json["images"][0]["bufferView"].as_u64().unwrap() as usize];
        assert!(
            !png["byteLength"].as_u64().unwrap().is_multiple_of(4),
            "the case needs an unaligned PNG: {png}"
        );
        assert_eq!(json["samplers"][0]["magFilter"], 9728, "NEAREST");
        assert_eq!(
            json["samplers"][0]["minFilter"], 9984,
            "NEAREST_MIPMAP_NEAREST"
        );
    }
    let (json, _) = chunks(&full);
    assert_eq!(
        json["scenes"][0]["nodes"],
        serde_json::json!([0, 1]),
        "mesh and root joint"
    );
    assert_eq!(json["nodes"][0]["skin"], 0);
    for sampler in json["animations"][0]["samplers"].as_array().unwrap() {
        let input = &json["accessors"][sampler["input"].as_u64().unwrap() as usize];
        assert!(
            input["min"].is_array() && input["max"].is_array(),
            "key times need min and max: {input}"
        );
    }
}
