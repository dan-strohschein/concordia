//! The procedural mesh provider (M3 phase 3.7a): shapes with hand-derived counts and bounds,
//! closed shapes that are watertight with outward winding, seeded determinism and GLB bytes.

use std::collections::BTreeMap;

use concordia_assets::MeshData;
use concordia_gen::mesh::{MeshRequest, SdfShape, build};

/// Positions welded to 1e-4 m, so seams and poles join.
fn weld(p: [f32; 3]) -> [i64; 3] {
    p.map(|c| (c * 1e4).round() as i64)
}

/// Every edge of every non-degenerate triangle is shared by exactly two triangles walking it in
/// opposite directions (closed and consistently wound), and the signed volume is positive
/// (outward), close to `volume`.
fn assert_closed(name: &str, m: &MeshData, volume: f64, tolerance: f64) {
    let signed = closed_volume(name, m);
    assert!(
        (signed - volume).abs() <= tolerance * volume,
        "{name}: volume {signed}, want {volume}"
    );
}

/// Checks that `m` is closed and consistently wound (as [`assert_closed`]); its signed volume.
fn closed_volume(name: &str, m: &MeshData) -> f64 {
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    let mut signed = 0.0f64;
    for t in m.indices.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.positions[i as usize]);
        let [wa, wb, wc] = [a, b, c].map(weld);
        if wa == wb || wb == wc || wc == wa {
            continue;
        }
        for (u, v) in [(wa, wb), (wb, wc), (wc, wa)] {
            *edges.entry((u, v)).or_default() += 1;
        }
        let [a, b, c] = [a, b, c].map(|p| p.map(f64::from));
        signed += (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0]))
            / 6.0;
    }
    for ((u, v), n) in &edges {
        assert_eq!(*n, 1, "{name}: edge {u:?}->{v:?} walked {n} times");
        assert_eq!(
            edges.get(&(*v, *u)),
            Some(&1),
            "{name}: edge {u:?}->{v:?} has no twin"
        );
    }
    signed
}

fn bounds(m: &MeshData) -> ([f32; 3], [f32; 3]) {
    m.aabb
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
}

/// A 1 m box has 4 vertices per face (flat normals): 24 vertices, 12 triangles, bounds ±0.5.
#[test]
fn box_mesh_has_24_vertices_12_triangles_and_unit_bounds() {
    let m = build(
        &MeshRequest::Box {
            size: [1.0, 1.0, 1.0],
        },
        0,
    )
    .unwrap();
    assert_eq!((m.positions.len(), m.indices.len() / 3), (24, 12));
    assert!(
        close(bounds(&m).0, [-0.5; 3]) && close(bounds(&m).1, [0.5; 3]),
        "{:?}",
        m.aabb
    );
    let tall = build(
        &MeshRequest::Box {
            size: [2.0, 4.0, 1.0],
        },
        0,
    )
    .unwrap();
    assert!(close(tall.aabb.1, [1.0, 2.0, 0.5]));
    assert_closed("box", &m, 1.0, 1e-4);
}

/// Closed shapes are watertight and outward, with volumes near the solids they approximate:
/// - sphere r = 1 (64 × 32): 4/3 π ≈ 4.18879, within 1%;
/// - capsule r = 0.5, cylinder part 1 m: π 0.25 · 1 + 4/3 π 0.125 ≈ 1.30900, within 1%;
/// - cylinder r = 0.5, h = 2 (64 sides): π 0.25 · 2 ≈ 1.57080, within 1%;
/// - torus R = 1, r = 0.25 (64 × 32): 2 π² R r² ≈ 1.23370, within 1%;
/// - lathe of a 1 × 1 rectangle profile ((0,0) (1,0) (1,1) (0,1)), 64 steps: a cylinder of
///   volume π ≈ 3.14159, within 1%;
/// - extrusion of a unit square by 2 m: exactly 2;
/// - SDF sphere r = 1 at 0.1 m cells: ≈ 4.18879 within 5%.
#[test]
fn generated_mesh_is_watertight_and_has_consistent_winding() {
    use std::f64::consts::PI;
    let cases: Vec<(&str, MeshRequest, f64, f64)> = vec![
        (
            "sphere",
            MeshRequest::Sphere {
                radius: 1.0,
                segments: 64,
                rings: 32,
            },
            4.0 / 3.0 * PI,
            0.01,
        ),
        (
            "capsule",
            MeshRequest::Capsule {
                radius: 0.5,
                height: 1.0,
                segments: 64,
                rings: 16,
            },
            PI * 0.25 + 4.0 / 3.0 * PI * 0.125,
            0.01,
        ),
        (
            "cylinder",
            MeshRequest::Cylinder {
                radius: 0.5,
                height: 2.0,
                segments: 64,
            },
            PI * 0.5,
            0.01,
        ),
        (
            "torus",
            MeshRequest::Torus {
                major: 1.0,
                minor: 0.25,
                segments: 64,
                sides: 32,
            },
            2.0 * PI * PI * 0.0625,
            0.01,
        ),
        (
            "lathe",
            MeshRequest::Lathe {
                profile: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                segments: 64,
            },
            PI,
            0.01,
        ),
        (
            "extrude",
            MeshRequest::Extrude {
                profile: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                depth: 2.0,
            },
            2.0,
            1e-4,
        ),
        (
            "sdf",
            MeshRequest::Sdf {
                shapes: vec![SdfShape::Sphere {
                    center: [0.0; 3],
                    radius: 1.0,
                }],
                smooth: 0.0,
                cell: 0.1,
            },
            4.0 / 3.0 * PI,
            0.05,
        ),
    ];
    for (name, request, volume, tolerance) in cases {
        let m = build(&request, 0).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(m.normals.len(), m.positions.len(), "{name}");
        assert_eq!(m.uv0.len(), m.positions.len(), "{name}");
        assert_closed(name, &m, volume, tolerance);
    }
}

/// A capsule of radius 0.5 and cylinder part 1 m stands 2 m tall: y from −1 to 1. A torus of
/// R 1, r 0.25 spans ±1.25 in x and z and ±0.25 in y. A 10 × 4 m heightfield of 20 × 8 cells
/// has 21 × 9 vertices and 2 · 160 triangles, within ±amplitude.
#[test]
fn shapes_have_their_sizes() {
    let c = build(
        &MeshRequest::Capsule {
            radius: 0.5,
            height: 1.0,
            segments: 16,
            rings: 8,
        },
        0,
    )
    .unwrap();
    assert!(
        (c.aabb.0[1] + 1.0).abs() < 1e-4 && (c.aabb.1[1] - 1.0).abs() < 1e-4,
        "{:?}",
        c.aabb
    );
    let t = build(
        &MeshRequest::Torus {
            major: 1.0,
            minor: 0.25,
            segments: 64,
            sides: 16,
        },
        0,
    )
    .unwrap();
    assert!(close(t.aabb.1, [1.25, 0.25, 1.25]), "{:?}", t.aabb);
    let h = build(
        &MeshRequest::Heightfield {
            size: [10.0, 4.0],
            cells: [20, 8],
            amplitude: 0.5,
            frequency: 1.0,
        },
        7,
    )
    .unwrap();
    assert_eq!((h.positions.len(), h.indices.len() / 3), (21 * 9, 320));
    assert!(h.aabb.0[1] >= -0.5 && h.aabb.1[1] <= 0.5, "{:?}", h.aabb);
    assert!(close([h.aabb.0[0], 0.0, h.aabb.0[2]], [-5.0, 0.0, -2.0]));
}

/// The same request and seed give the same bytes; a seeded shape changes with the seed.
#[test]
fn generation_is_deterministic_for_a_seed() {
    let req = MeshRequest::Heightfield {
        size: [4.0, 4.0],
        cells: [16, 16],
        amplitude: 1.0,
        frequency: 2.0,
    };
    let glb = |seed| concordia_gen::glb::write_glb(&build(&req, seed).unwrap()).unwrap();
    assert_eq!(glb(3), glb(3));
    assert_ne!(glb(3), glb(4));
    let bytes = glb(3);
    assert_eq!(&bytes[0..4], b"glTF", "a GLB header");
    assert_eq!(
        u32::from_le_bytes(bytes[4..8].try_into().unwrap()),
        2,
        "glTF 2"
    );
    assert_eq!(
        u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
        bytes.len()
    );
}

/// Requests are validated: a radius must be positive, segments at least 3, a profile at least
/// 3 points, an SDF at least one shape and a cell size at most a tenth of its extent.
#[test]
fn bad_requests_are_refused_naming_the_field() {
    let bad = [
        (
            MeshRequest::Sphere {
                radius: 0.0,
                segments: 16,
                rings: 8,
            },
            "radius",
        ),
        (
            MeshRequest::Cylinder {
                radius: 1.0,
                height: 1.0,
                segments: 2,
            },
            "segments",
        ),
        (
            MeshRequest::Extrude {
                profile: vec![[0.0, 0.0], [1.0, 0.0]],
                depth: 1.0,
            },
            "profile",
        ),
        (
            MeshRequest::Box {
                size: [1.0, -1.0, 1.0],
            },
            "size",
        ),
        (
            MeshRequest::Sdf {
                shapes: vec![],
                smooth: 0.0,
                cell: 0.1,
            },
            "shapes",
        ),
        (
            MeshRequest::Sdf {
                shapes: vec![SdfShape::Sphere {
                    center: [0.0; 3],
                    radius: 1.0,
                }],
                smooth: 0.0,
                cell: 1.0,
            },
            "cell",
        ),
    ];
    for (req, field) in bad {
        let err = build(&req, 0).unwrap_err().to_string();
        assert!(err.contains(field), "{req:?}: {err}");
    }
}

/// BLAKE3 of the GLB for `request` and `seed`.
fn glb_hash(request: &MeshRequest, seed: u64) -> String {
    let bytes = concordia_gen::glb::write_glb(&build(request, seed).unwrap()).unwrap();
    blake3::hash(&bytes).to_hex().to_string()
}

/// The shared surface-nets mesher and the generalized noise (M4 4.4c) give the same bytes as
/// before for every existing seeded or meshed request (hashes pinned from 3.7a's code).
#[test]
fn existing_sdf_and_heightfield_bytes_are_unchanged() {
    let sdf = MeshRequest::Sdf {
        shapes: vec![
            SdfShape::Sphere {
                center: [0.0, 0.0, 0.0],
                radius: 1.0,
            },
            SdfShape::Box {
                center: [0.8, 0.3, 0.0],
                half: [0.5, 0.4, 0.6],
            },
        ],
        smooth: 0.3,
        cell: 0.05,
    };
    let ground = MeshRequest::Heightfield {
        size: [12.0, 9.0],
        cells: [40, 30],
        amplitude: 1.5,
        frequency: 0.7,
    };
    assert_eq!(
        glb_hash(&sdf, 0),
        "9d998622ec1fc8effdf58fdc806b41935bc7e1e4921dc0d79894f865617c84a5"
    );
    assert_eq!(
        glb_hash(&ground, 11),
        "0d1c5a01d5db15b7ebe2bb25a538ad637d1b5d4e428a94fa0519671939627a4f"
    );
}

fn rock(detail: u32) -> MeshRequest {
    MeshRequest::Rock {
        size: [3.0, 2.0, 2.4],
        detail,
        roughness: 0.2,
        strata: 0.4,
        lumps: 4,
    }
}

/// Seeded SDF rocks (M4 4.4c) are closed and wound outward, whatever their lumps, noise and
/// strata; their volume is positive and below their box's.
#[test]
fn rock_is_watertight_with_outward_winding() {
    for seed in [1, 2, 3] {
        for (name, request) in [
            ("rock", rock(48)),
            (
                "smooth",
                MeshRequest::Rock {
                    size: [1.0, 1.0, 1.0],
                    detail: 40,
                    roughness: 0.0,
                    strata: 0.0,
                    lumps: 1,
                },
            ),
        ] {
            let m = build(&request, seed).unwrap_or_else(|e| panic!("{name} {seed}: {e}"));
            assert_eq!(m.normals.len(), m.positions.len());
            let volume = closed_volume(&format!("{name} {seed}"), &m);
            assert!(
                volume > 0.0 && volume < 3.0 * 2.0 * 2.4,
                "{name} {seed}: {volume}"
            );
        }
    }
}

/// Twice the detail is about four times the triangles (a surface, not a volume); the seed
/// changes the rock and the same seed repeats it.
#[test]
fn rock_triangle_counts_follow_detail() {
    let tris = |detail| build(&rock(detail), 5).unwrap().indices.len() / 3;
    let (coarse, fine) = (tris(40), tris(80));
    let ratio = fine as f64 / coarse as f64;
    assert!((3.0..=5.0).contains(&ratio), "{coarse} → {fine}: {ratio}");
    assert_eq!(glb_hash(&rock(40), 5), glb_hash(&rock(40), 5));
    assert_ne!(glb_hash(&rock(40), 5), glb_hash(&rock(40), 6));
}

/// Rock requests name the bad field: sizes positive, detail 8–250 cells, roughness 0–0.5,
/// strata ≥ 0, lumps 1–8.
#[test]
fn rock_requests_are_validated() {
    let with = |f: &dyn Fn(&mut MeshRequest)| {
        let mut r = rock(40);
        f(&mut r);
        r
    };
    let cases: Vec<(MeshRequest, &str)> = vec![
        (
            with(&|r| {
                if let MeshRequest::Rock { size, .. } = r {
                    size[1] = 0.0
                }
            }),
            "size",
        ),
        (
            with(&|r| {
                if let MeshRequest::Rock { detail, .. } = r {
                    *detail = 4
                }
            }),
            "detail",
        ),
        (
            with(&|r| {
                if let MeshRequest::Rock { detail, .. } = r {
                    *detail = 251
                }
            }),
            "detail",
        ),
        (
            with(&|r| {
                if let MeshRequest::Rock { roughness, .. } = r {
                    *roughness = 0.6
                }
            }),
            "roughness",
        ),
        (
            with(&|r| {
                if let MeshRequest::Rock { roughness, .. } = r {
                    *roughness = f32::NAN
                }
            }),
            "roughness",
        ),
        (
            with(&|r| {
                if let MeshRequest::Rock { strata, .. } = r {
                    *strata = -1.0
                }
            }),
            "strata",
        ),
        (
            with(&|r| {
                if let MeshRequest::Rock { lumps, .. } = r {
                    *lumps = 0
                }
            }),
            "lumps",
        ),
        (
            with(&|r| {
                if let MeshRequest::Rock { lumps, .. } = r {
                    *lumps = 9
                }
            }),
            "lumps",
        ),
    ];
    for (req, field) in cases {
        let err = build(&req, 0).unwrap_err().to_string();
        assert!(err.starts_with(field), "{req:?}: {err}");
    }
}

/// The urn's recipe (`examples/m4-lighting/assets/urn.glb`): a 128×64 UV sphere.
const URN: MeshRequest = MeshRequest::Sphere {
    radius: 0.5,
    segments: 128,
    rings: 64,
};

/// The urn makes the same bytes on every OS (M7 7.0b N4): the sphere's and the swept shapes'
/// trigonometry is `libm`'s, not the platform's `sinf`/`cosf` (glibc's and macOS's differ in the
/// last bit for some angles, so the urn's hash differed between Linux and the Mac). The hashes
/// are pinned here and checked on every OS the suite runs on.
#[test]
fn urn_generation_is_bit_identical_across_platforms() {
    assert_eq!(
        glb_hash(&URN, 1),
        "e8e1410df1d52a04b7e5839f380c5a6ba579f85b6559c9b4faf710ad574305de"
    );
    let swept = [
        MeshRequest::Capsule {
            radius: 0.4,
            height: 1.0,
            segments: 48,
            rings: 12,
        },
        MeshRequest::Cylinder {
            radius: 0.3,
            height: 2.0,
            segments: 64,
        },
        MeshRequest::Torus {
            major: 1.0,
            minor: 0.25,
            segments: 96,
            sides: 32,
        },
    ];
    let got: Vec<String> = swept.iter().map(|r| glb_hash(r, 0)).collect();
    assert_eq!(
        got,
        [
            "75dd62e646718c462a49f8deeab1d7dc134771762893ec2fd8dea4cdf08b5e59",
            "fd206aa896d251459a424fdfe0042b3ad55670aaef3d718bd68449f819e1f294",
            "3811b44a1f55a3224671602aed8507f4ce7e4d00f2367feb59db566fda95d991",
        ]
    );
}

/// Every procedural recipe in `examples/` (bar the garments, which need their wearer's skin and
/// are checked by the quarry's tests) regenerates to the output hash its sidecar records, so
/// `gen.restore` works on every OS, not only where the files were first made.
#[test]
fn every_example_recipe_restores_to_its_recorded_hash() {
    use concordia_gen::{GenContext, ProviderRegistry};
    fn sidecars(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if !name.starts_with('.') && name != "target" {
                    sidecars(&path, out);
                }
            } else if name.ends_with(".import.ron") {
                out.push(path);
            }
        }
    }
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut paths = Vec::new();
    sidecars(&examples, &mut paths);
    let registry = ProviderRegistry::procedural();
    let (mut checked, mut failed) = (Vec::new(), Vec::new());
    for path in paths {
        let sidecar = concordia_assets::Sidecar::read(&path).unwrap();
        let Some(recipe) = sidecar.provenance.filter(|p| p.output.is_some()) else {
            continue;
        };
        let Some(provider) = registry.get(&recipe.provider) else {
            continue;
        };
        if !provider.procedural() || !provider.skins(&recipe.request).is_empty() {
            continue;
        }
        let project = path
            .ancestors()
            .find(|a| a.join("concordia.toml").is_file());
        let ctx = GenContext::new(project.unwrap_or(&examples));
        let name = path.strip_prefix(&examples).unwrap().display().to_string();
        match concordia_gen::restore::regenerate(&registry, &recipe, &ctx) {
            Ok(_) => checked.push(name),
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    assert!(
        checked
            .iter()
            .any(|n| n.ends_with("m4-lighting/assets/urn.glb.import.ron")),
        "{checked:?}"
    );
}
