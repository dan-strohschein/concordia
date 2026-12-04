//! The second UV set (M5 5.0). Blender isn't on every machine, so the fixture is a hand-written
//! ASCII FBX 7.4 triangle with two UV layers (FBX's V is up; the engine's is down).

mod common;

use common::Project;

/// One triangle, its first UV layer covering the unit square's corner, its second a smaller one.
const TWO_UV_SETS: &str = r#"; FBX 7.4.0 project file
FBXHeaderExtension:  {
    FBXHeaderVersion: 1003
    FBXVersion: 7400
}
GlobalSettings:  {
    Version: 1000
    Properties70:  {
        P: "UpAxis", "int", "Integer", "",1
        P: "UpAxisSign", "int", "Integer", "",1
        P: "FrontAxis", "int", "Integer", "",2
        P: "FrontAxisSign", "int", "Integer", "",1
        P: "CoordAxis", "int", "Integer", "",0
        P: "CoordAxisSign", "int", "Integer", "",1
        P: "UnitScaleFactor", "double", "Number", "",100
    }
}
Objects:  {
    Geometry: 1000, "Geometry::Tri", "Mesh" {
        Vertices: *9 {
            a: 0,0,0,1,0,0,0,1,0
        }
        PolygonVertexIndex: *3 {
            a: 0,1,-3
        }
        GeometryVersion: 124
        LayerElementUV: 0 {
            Version: 101
            Name: "UVMap"
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "IndexToDirect"
            UV: *6 {
                a: 0,0,1,0,0,1
            }
            UVIndex: *3 {
                a: 0,1,2
            }
        }
        LayerElementUV: 1 {
            Version: 101
            Name: "Lightmap"
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "IndexToDirect"
            UV: *6 {
                a: 0.5,0.5,0.75,0.5,0.5,0.75
            }
            UVIndex: *3 {
                a: 0,1,2
            }
        }
        Layer: 0 {
            Version: 100
            LayerElement:  {
                Type: "LayerElementUV"
                TypedIndex: 0
            }
        }
        Layer: 1 {
            Version: 100
            LayerElement:  {
                Type: "LayerElementUV"
                TypedIndex: 1
            }
        }
    }
    Model: 2000, "Model::Tri", "Mesh" {
        Version: 232
        Properties70:  {
        }
    }
}
Connections:  {
    C: "OO",2000,0
    C: "OO",1000,2000
}
"#;

#[test]
fn fbx_imports_the_second_uv_set() {
    let mut p = Project::new();
    let report = p.bytes("two_uvs.fbx", TWO_UV_SETS.as_bytes()).unwrap();
    let mesh = p.mesh(&report, "mesh/Tri/0");
    assert_eq!(mesh.uv1.len(), mesh.uv0.len(), "a second set per vertex");
    let mut pairs: Vec<_> = mesh.uv0.iter().zip(&mesh.uv1).collect();
    pairs.sort_by(|a, b| a.0.partial_cmp(b.0).unwrap());
    assert_eq!(
        pairs,
        [
            (&[0.0, 0.0], &[0.5, 0.25]),
            (&[0.0, 1.0], &[0.5, 0.5]),
            (&[1.0, 1.0], &[0.75, 0.5]),
        ],
        "each vertex keeps its own pair, V flipped like uv0"
    );
}

#[test]
fn a_mesh_with_one_uv_set_has_no_second() {
    let mut p = Project::new();
    let report = p.fixture("static_quad.fbx").unwrap();
    let quad = p.mesh(&report, "mesh/Quad/0");
    assert!(!quad.uv0.is_empty());
    assert!(quad.uv1.is_empty(), "{:?}", quad.uv1);
}

/// A quad of two triangles sharing an edge: the first UV set is continuous across it, the second
/// has a seam there (each triangle its own lightmap island).
fn lightmap_seam() -> String {
    TWO_UV_SETS
        .replace("Vertices: *9 {\n            a: 0,0,0,1,0,0,0,1,0", "Vertices: *12 {\n            a: 0,0,0,1,0,0,0,1,0,1,1,0")
        .replace("PolygonVertexIndex: *3 {\n            a: 0,1,-3", "PolygonVertexIndex: *6 {\n            a: 0,1,-3,1,3,-3")
        .replace(
            "UV: *6 {\n                a: 0,0,1,0,0,1\n            }\n            UVIndex: *3 {\n                a: 0,1,2",
            "UV: *8 {\n                a: 0,0,1,0,0,1,1,1\n            }\n            UVIndex: *6 {\n                a: 0,1,2,1,3,2",
        )
        .replace(
            "UV: *6 {\n                a: 0.5,0.5,0.75,0.5,0.5,0.75\n            }\n            UVIndex: *3 {\n                a: 0,1,2",
            "UV: *12 {\n                a: 0,0,0.4,0,0,0.4,0.6,0,0.6,0.4,1,0.4\n            }\n            UVIndex: *6 {\n                a: 0,1,2,3,4,5",
        )
}

#[test]
fn a_second_set_seam_splits_vertices_the_first_set_shares() {
    let text = lightmap_seam();
    assert_ne!(text, TWO_UV_SETS, "the fixture was rewritten");
    let mut p = Project::new();
    let report = p.bytes("seam.fbx", text.as_bytes()).unwrap();
    let mesh = p.mesh(&report, "mesh/Tri/0");
    assert_eq!(
        mesh.positions.len(),
        6,
        "the shared edge's corners differ in uv1, so they stay apart: {:?}",
        mesh.uv1
    );
    let mut uv1: Vec<_> = mesh
        .uv1
        .iter()
        .map(|[u, v]| ((u * 10.0).round() as i32, (v * 10.0).round() as i32))
        .collect();
    uv1.sort();
    uv1.dedup();
    assert_eq!(uv1.len(), 6, "every lightmap corner is kept: {uv1:?}");
}
