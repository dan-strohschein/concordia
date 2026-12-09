use super::*;

fn tri() -> MeshArrays {
    MeshArrays {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        indices: vec![0, 1, 2],
        ..MeshArrays::default()
    }
}

fn mesh_id() -> TransientId {
    TransientId::scripted(TransientKind::Mesh, 1, 0)
}

#[test]
fn good_ops_pass() {
    assert_eq!(AssetOp::CreateMesh(tri()).check(), Ok(()));
    let patch = MeshPatch {
        positions: vec![[0.0; 3]; 2],
        colors: vec![[1.0; 4]; 2],
        ..MeshPatch::default()
    };
    assert_eq!(AssetOp::PatchMesh(mesh_id(), patch).check(), Ok(()));
}

/// A way to break a mesh, and what its error must say.
type Breakage = (fn(&mut MeshArrays), &'static str);

#[test]
fn bad_meshes_name_the_field() {
    let cases: [Breakage; 5] = [
        (|m| m.indices = vec![0, 1], "whole triangles"),
        (|m| m.indices = vec![0, 1, 3], "indices[2]: 3 is past"),
        (|m| m.normals = vec![[0.0; 3]; 2], "normals: 2 entries"),
        (|m| m.positions[1][2] = f32::NAN, "positions[1]: NaN"),
        (|m| m.positions.clear(), "needs vertices"),
    ];
    for (spoil, expected) in cases {
        let mut m = tri();
        spoil(&mut m);
        let err = AssetOp::CreateMesh(m).check().unwrap_err();
        assert!(err.contains(expected), "{err} lacks {expected}");
    }
}

#[test]
fn bad_patches_params_and_textures_are_refused() {
    let uneven = MeshPatch {
        positions: vec![[0.0; 3]; 2],
        uv0: vec![[0.0; 2]; 3],
        ..MeshPatch::default()
    };
    assert!(AssetOp::PatchMesh(mesh_id(), uneven).check().is_err());
    let nothing = AssetOp::PatchMesh(mesh_id(), MeshPatch::default()).check();
    assert!(nothing.unwrap_err().contains("changes nothing"));
    let material = TransientId::scripted(TransientKind::Material, 1, 1);
    let wrong_kind = AssetOp::PatchMesh(material, MeshPatch::default()).check();
    assert!(
        wrong_kind
            .unwrap_err()
            .contains("is a material, not a mesh")
    );
    for value in [
        ParamValue::Vector(vec![]),
        ParamValue::Vector(vec![1.0; 5]),
        ParamValue::Scalar(f32::INFINITY),
        ParamValue::Json(String::new()),
    ] {
        let params = vec![Param {
            name: "surface.base_color".into(),
            value,
        }];
        assert!(AssetOp::SetParams(material, params).check().is_err());
    }
    let image = TextureImage {
        width: 2,
        height: 2,
        format: PixelFormat::Rgba8Srgb,
        bytes: vec![0; 15],
    };
    let err = AssetOp::CreateTexture(image).check().unwrap_err();
    assert!(err.contains("needs 16 bytes"), "{err}");
}
