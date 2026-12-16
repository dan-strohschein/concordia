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

/// Two triangles of a quad added corner by corner (six vertices, no indices), as SurfaceTool
/// gets them; the shared edge's corners are equal.
fn quad_corners(uv_seam: bool) -> MeshArrays {
    let p = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
    ];
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let corners = [0, 1, 2, 0, 2, 3];
    let mut uv0: Vec<[f32; 2]> = corners.iter().map(|&c| uv[c]).collect();
    if uv_seam {
        uv0[3] = [0.5, 0.5];
    }
    MeshArrays {
        positions: corners.iter().map(|&c| p[c]).collect(),
        uv0,
        ..MeshArrays::default()
    }
}

#[test]
fn indexed_merges_equal_vertices_in_first_use_order() {
    let merged = quad_corners(false).indexed();
    assert_eq!(merged.positions.len(), 4, "{merged:?}");
    assert_eq!(merged.indices, [0, 1, 2, 0, 2, 3]);
    assert_eq!(merged.uv0.len(), 4);
    assert!(merged.normals.is_empty() && merged.colors.is_empty());
    merged.check().unwrap();
}

#[test]
fn indexed_keeps_vertices_that_differ_in_any_attribute() {
    let seam = quad_corners(true).indexed();
    assert_eq!(seam.positions.len(), 5, "the corner with its own UV stays");
    assert_eq!(seam.indices, [0, 1, 2, 3, 2, 4]);
    let mut signed = quad_corners(false);
    signed.positions[3] = [-0.0, 0.0, 0.0];
    assert_eq!(
        signed.indexed().positions.len(),
        5,
        "-0.0 is not 0.0 bit for bit"
    );
}

#[test]
fn indexed_remaps_given_indices_and_is_idempotent() {
    let mut given = quad_corners(false);
    given.indices = vec![5, 4, 3, 2, 1, 0];
    let once = given.indexed();
    assert_eq!(once.indices, [3, 2, 0, 2, 1, 0]);
    assert_eq!(
        once.positions[0], [0.0; 3],
        "survivors keep vertex order, not index order"
    );
    assert_eq!(once.clone().indexed(), once);
}

/// Custom data must cover every vertex; joints and weights are read only; an effect needs text
/// (M21 21.50).
#[test]
fn custom_data_skins_and_effects_are_checked() {
    let custom = MeshArrays {
        custom0: vec![[1.0, 2.0, 3.0, 4.0]; 3],
        ..tri()
    };
    assert_eq!(AssetOp::CreateMesh(custom).check(), Ok(()));
    let short = MeshArrays {
        custom0: vec![[0.0; 4]; 2],
        ..tri()
    };
    let err = AssetOp::CreateMesh(short).check().unwrap_err();
    assert!(err.contains("custom0"), "{err}");
    let skinned = MeshArrays {
        joints: vec![[0; 4]; 3],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
        ..tri()
    };
    let err = AssetOp::CreateMesh(skinned).check().unwrap_err();
    assert!(err.contains("aren't skinned"), "{err}");
    assert!(AssetOp::CreateEffect(String::new()).check().is_err());
    assert_eq!(
        AssetOp::CreateEffect("(emitters: [])".into()).creates(),
        Some(TransientKind::Effect)
    );
}

/// Merging vertices keeps custom data apart (M21 21.50).
#[test]
fn indexed_keeps_vertices_whose_custom_data_differs() {
    let mut m = quad_corners(false);
    m.custom0 = (0..m.positions.len())
        .map(|i| [i as f32, 0.0, 0.0, 0.0])
        .collect();
    let n = m.positions.len();
    let indexed = m.indexed();
    assert_eq!(indexed.positions.len(), n);
    assert_eq!(indexed.custom0.len(), n);
}

/// CUSTOM1–3 streams are checked and kept apart like `custom0` (M21 21.56).
#[test]
fn custom_streams_one_to_three_are_checked_and_kept_apart() {
    for k in 1..=3 {
        let mut m = tri();
        let mut short = tri();
        let stream = vec![[k as f32, 2.0, 3.0, 4.0]; 3];
        match k {
            1 => (m.custom1, short.custom1) = (stream, vec![[0.0; 4]; 2]),
            2 => (m.custom2, short.custom2) = (stream, vec![[0.0; 4]; 2]),
            _ => (m.custom3, short.custom3) = (stream, vec![[0.0; 4]; 2]),
        }
        assert_eq!(AssetOp::CreateMesh(m.clone()).check(), Ok(()));
        let err = AssetOp::CreateMesh(short).check().unwrap_err();
        assert!(err.contains(&format!("custom{k}")), "{err}");
        assert_eq!(m.customs()[k].len(), 3);
    }
    let mut m = quad_corners(false);
    m.custom2 = (0..m.positions.len())
        .map(|i| [0.0, 0.0, i as f32, 0.0])
        .collect();
    let n = m.positions.len();
    let indexed = m.indexed();
    assert_eq!(
        indexed.positions.len(),
        n,
        "differing CUSTOM2 keeps vertices apart"
    );
    assert_eq!(indexed.custom2.len(), n);
    let mut nan = tri();
    nan.custom3 = vec![[f32::NAN, 0.0, 0.0, 0.0]; 3];
    assert!(AssetOp::CreateMesh(nan).check().is_err());
}
