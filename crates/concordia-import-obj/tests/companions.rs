//! An OBJ's `.mtl` libraries and the textures they name are its companions (M21 cleanup of
//! 21.1): part of its import key, watched, and read by scene importers through its outline.

mod common;

use std::path::Path;

use common::{Project, fixture};
use concordia_assets::Importer;
use concordia_import_model::OutlineReader;
use concordia_import_obj::ObjImporter;

/// An outline part: its mesh and material sub-paths.
type Part<'a> = (&'a str, Option<&'a str>);

/// `name`'s fixture bytes.
fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap()
}

#[test]
fn companions_are_the_mtllib_files_beside_it_once_each() {
    let obj = b"mtllib a.mtl\nmtllib sub\\b.mtl\n  mtllib  a.mtl \nmtllib ../up.mtl\n\
        mtllib /abs.mtl\nmtllib C:/x.mtl\nmtllib ../../out.mtl\nmtllib\n# mtllib c.mtl\n";
    assert_eq!(
        ObjImporter.companions(Path::new("m/x.obj"), obj),
        ["a.mtl", "sub/b.mtl", "../up.mtl"],
        "absolute names and ones climbing out are left to the import's warning"
    );
    assert!(
        ObjImporter
            .companions(Path::new("x.obj"), b"v 0 0 0\n")
            .is_empty()
    );
}

#[test]
fn all_companions_add_the_textures_the_mtl_names() {
    let mtl = bytes("groups.mtl");
    let read = |name: &str| (name == "groups.mtl").then(|| mtl.clone());
    assert_eq!(
        ObjImporter.all_companions(Path::new("groups.obj"), &bytes("groups.obj"), &read),
        ["groups.mtl", "checker.png"],
        "map_Kd and map_Bump name one file"
    );
    let missing = |_: &str| None;
    assert_eq!(
        ObjImporter.all_companions(Path::new("groups.obj"), &bytes("groups.obj"), &missing),
        ["groups.mtl"],
        "a missing library names nothing more"
    );
    let textures =
        b"newmtl A\nmap_Kd t/a.png\nmap_Ke ../e.png\nbump C:/b.png\nnewmtl B\nmap_Kd /n.png\n";
    let read = |_: &str| Some(textures.to_vec());
    assert_eq!(
        ObjImporter.all_companions(Path::new("m/x.obj"), b"mtllib x.mtl\n", &read),
        ["x.mtl", "../e.png", "t/a.png"],
        "in the import's order (a material's emissive map first)"
    );
}

#[test]
fn editing_the_mtl_or_its_texture_changes_the_key_and_reimports() {
    let mut p = Project::new();
    let id = p
        .fixtures(&["groups.obj", "groups.mtl", "checker.png"])
        .unwrap()
        .id;
    for name in ["groups.mtl", "checker.png"] {
        let key = p.db.source_key(id).unwrap();
        let file = p.dir.path().join(name);
        let mut edited = std::fs::read(&file).unwrap();
        edited.extend_from_slice(b"\n");
        std::fs::write(&file, edited).unwrap();
        assert_ne!(p.db.source_key(id).unwrap(), key, "{name} is keyed");
        assert_eq!(
            p.db.on_files_changed(&[file]),
            vec![id],
            "{name} is watched"
        );
    }
    let mtl = p.dir.path().join("groups.mtl");
    let text = std::fs::read_to_string(&mtl).unwrap();
    std::fs::write(&mtl, text.replace("Kd 0.8 0.1 0.1", "Kd 0.2 0.1 0.1")).unwrap();
    let report = p.db.import(Path::new("groups.obj")).unwrap();
    assert!(!report.cached, "the edited material re-imports");
}

#[test]
fn the_outline_names_meshes_and_parts_as_the_import_does() {
    let mut p = Project::new();
    let report = p
        .fixtures(&["groups.obj", "groups.mtl", "checker.png"])
        .unwrap();
    let outline = ObjImporter
        .outline_at(Path::new("models/groups.obj"), &bytes("groups.obj"))
        .unwrap();
    let parts: Vec<(&str, Vec<Part<'_>>)> = outline
        .tree
        .nodes
        .iter()
        .map(|n| {
            let parts = n
                .parts
                .iter()
                .map(|p| (p.mesh.as_str(), p.material.as_deref()))
                .collect();
            (n.name.as_str(), parts)
        })
        .collect();
    assert_eq!(
        parts,
        [
            (
                "Base",
                vec![
                    ("mesh/Base/0", Some("material/Red")),
                    ("mesh/Base/1", Some("material/Blue"))
                ]
            ),
            ("Lid", vec![("mesh/Lid/0", Some("material/Green"))]),
        ]
    );
    for node in &outline.tree.nodes {
        for part in &node.parts {
            Project::sub(&report, &part.mesh);
            Project::sub(&report, part.material.as_deref().unwrap());
        }
    }
    let loose = ObjImporter
        .outline_at(
            Path::new("m/rock.obj"),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
    assert_eq!(
        loose.tree.nodes[0].name, "rock",
        "loose faces take the stem"
    );
    assert!(ObjImporter.outline(b"v 0 0 0\n").is_err(), "no faces");
}
