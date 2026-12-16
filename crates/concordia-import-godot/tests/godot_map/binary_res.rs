//! M21 21.54: Godot's binary resource format (`.res`) reads into the same document a `.tres`
//! does. Every fixture is written here: a small encoder turns a parsed `.tres` into the bytes
//! Godot's binary saver lays out (header, string table, external and internal resources,
//! binary variants), so the two front ends can be compared value for value.

use std::collections::HashMap;

use concordia_import_godot::binary::{is_binary, parse_binary};
use concordia_import_godot::text::{GodotVariant as V, ResourceRef};
use concordia_import_godot::{ResourceDocument, Uid, UidIndex};
use concordia_interchange::{IxDocument, IxMeshGeometry, Severity};

use crate::meshes::{compressed_surface, plain_surface};
use crate::support::Project;

const NAMED_IDS: u32 = 1;
const UIDS: u32 = 2;
const REAL64: u32 = 4;
const SCRIPT_CLASS: u32 = 8;

/// The uid text's number (`Uid::from_id`'s inverse).
fn uid_number(uid: &Uid) -> i64 {
    const DIGITS: &str = "abcdefghijklmnopqrstuvwxy012345678";
    let text = uid.to_text();
    text["uid://".len()..]
        .chars()
        .fold(0i64, |n, c| n * 34 + DIGITS.find(c).unwrap() as i64)
}

/// Writes a parsed `.tres` as a binary `.res`, the way Godot's binary saver lays it out.
struct Writer {
    out: Vec<u8>,
    real64: bool,
    strings: Vec<String>,
    ext: HashMap<String, u32>,
    sub: HashMap<String, u32>,
}

impl Writer {
    fn u32(&mut self, v: u32) {
        self.out.extend(v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.out.extend(v.to_le_bytes());
    }

    fn real(&mut self, v: f64) {
        match self.real64 {
            true => self.out.extend(v.to_le_bytes()),
            false => self.out.extend((v as f32).to_le_bytes()),
        }
    }

    fn reals(&mut self, vs: &[f64]) {
        vs.iter().for_each(|v| self.real(*v));
    }

    fn string(&mut self, s: &str) {
        self.u32(s.len() as u32 + 1);
        self.out.extend(s.as_bytes());
        self.out.push(0);
    }

    /// A name: interned in the string table.
    fn name(&mut self, s: &str) {
        let i = match self.strings.iter().position(|x| x == s) {
            Some(i) => i,
            None => {
                self.strings.push(s.to_owned());
                self.strings.len() - 1
            }
        };
        self.u32(i as u32);
    }

    fn variant(&mut self, v: &V) {
        match v {
            V::Nil => self.u32(1),
            V::Bool(b) => {
                self.u32(2);
                self.u32(u32::from(*b));
            }
            V::Int(i) => match i32::try_from(*i) {
                Ok(small) => {
                    self.u32(3);
                    self.u32(small as u32);
                }
                Err(_) => {
                    self.u32(40);
                    self.u64(*i as u64);
                }
            },
            V::Float(f) if f64::from(*f as f32) == *f || self.real64 => {
                self.u32(4);
                self.real(*f);
            }
            V::Float(f) => {
                self.u32(41);
                self.out.extend(f.to_le_bytes());
            }
            V::String(s) => {
                self.u32(5);
                self.string(s);
            }
            V::StringName(s) => {
                self.u32(44);
                self.string(s);
            }
            V::Vector2(x) => {
                self.u32(10);
                self.reals(x);
            }
            V::Vector3(x) => {
                self.u32(12);
                self.reals(x);
            }
            V::Vector4(x) => {
                self.u32(50);
                self.reals(x);
            }
            V::Quaternion(x) => {
                self.u32(14);
                self.reals(x);
            }
            V::Aabb(x) => {
                self.u32(15);
                self.reals(x);
            }
            V::Transform3D(x) => {
                self.u32(17);
                self.reals(x);
            }
            V::Color(c) => {
                self.u32(20);
                c.iter()
                    .for_each(|v| self.out.extend((*v as f32).to_le_bytes()));
            }
            V::NodePath(p) => self.node_path(p),
            V::Array(items) => {
                self.u32(30);
                self.u32(items.len() as u32);
                items.iter().for_each(|i| self.variant(i));
            }
            V::Dictionary(entries) => {
                self.u32(26);
                self.u32(entries.len() as u32);
                for (k, v) in entries {
                    self.variant(k);
                    self.variant(v);
                }
            }
            V::Resource(ResourceRef::Internal(id)) => {
                self.u32(24);
                self.u32(2);
                let i = self.sub[id];
                self.u32(i);
            }
            V::Resource(ResourceRef::External(id)) => {
                self.u32(24);
                self.u32(3);
                let i = self.ext[id];
                self.u32(i);
            }
            V::PackedByteArray(b) => {
                self.u32(31);
                self.u32(b.len() as u32);
                self.out.extend(b);
                self.out.extend(vec![0; (4 - b.len() % 4) % 4]);
            }
            V::PackedInt32Array(xs) => {
                self.u32(32);
                self.u32(xs.len() as u32);
                xs.iter().for_each(|x| self.out.extend(x.to_le_bytes()));
            }
            V::PackedFloat32Array(xs) => {
                self.u32(33);
                self.u32(xs.len() as u32);
                xs.iter().for_each(|x| self.out.extend(x.to_le_bytes()));
            }
            V::PackedStringArray(xs) => {
                self.u32(34);
                self.u32(xs.len() as u32);
                xs.iter().for_each(|x| self.string(x));
            }
            V::PackedVector3Array(xs) => {
                self.u32(35);
                self.u32(xs.len() as u32);
                xs.iter().for_each(|x| self.reals(x));
            }
            other => panic!("the test writer doesn't encode {other:?}"),
        }
    }

    fn node_path(&mut self, path: &str) {
        let (names, subs) = path.split_once(':').unwrap_or((path, ""));
        let absolute = names.starts_with('/');
        let names: Vec<&str> = names.trim_start_matches('/').split('/').collect();
        let subs: Vec<&str> = subs.split(':').filter(|s| !s.is_empty()).collect();
        self.u32(22);
        self.out.extend((names.len() as u16).to_le_bytes());
        let flag = if absolute { 0x8000 } else { 0 };
        self.out.extend((subs.len() as u16 | flag).to_le_bytes());
        names.iter().for_each(|n| self.name(n));
        subs.iter().for_each(|n| self.name(n));
    }

    /// One internal resource's body: type, then its properties.
    fn body(&mut self, type_name: &str, props: &[(String, V)]) -> Vec<u8> {
        let start = self.out.len();
        self.string(type_name);
        self.u32(props.len() as u32);
        for (k, v) in props {
            self.name(k);
            self.variant(v);
        }
        self.out.split_off(start)
    }
}

/// `doc` (a parsed `.tres`) as binary `.res` bytes, with `real64` reals.
fn to_res(doc: &ResourceDocument, real64: bool) -> Vec<u8> {
    let mut w = Writer {
        out: Vec::new(),
        real64,
        strings: Vec::new(),
        ext: HashMap::new(),
        sub: HashMap::new(),
    };
    for (i, e) in doc.ext_resources.iter().enumerate() {
        w.ext.insert(e.id.clone(), i as u32);
    }
    for (i, s) in doc.sub_resources.iter().enumerate() {
        w.sub.insert(s.id.clone(), i as u32);
    }
    let props = |ps: &[concordia_import_godot::text::Property]| -> Vec<(String, V)> {
        ps.iter()
            .map(|p| (p.key.clone(), p.value.clone()))
            .collect()
    };
    let mut bodies: Vec<(String, Vec<u8>)> = Vec::new();
    for s in &doc.sub_resources {
        let b = w.body(&s.type_name, &props(&s.properties));
        bodies.push((format!("local://{}", s.id), b));
    }
    let main_type = doc.header.resource_type.clone().unwrap();
    let main = props(&doc.resource.as_ref().unwrap().properties);
    let b = w.body(&main_type, &main);
    bodies.push((String::new(), b));
    // The head: magic, header, tables; then the bodies at their offsets.
    let mut h = Writer {
        out: b"RSRC".to_vec(),
        real64,
        strings: Vec::new(),
        ext: HashMap::new(),
        sub: HashMap::new(),
    };
    h.u32(0); // little-endian
    h.u32(0);
    h.u32(4);
    h.u32(6);
    h.u32(6); // format version
    h.string(&main_type);
    h.u64(0); // no import metadata
    let mut flags = NAMED_IDS | UIDS;
    flags |= if real64 { REAL64 } else { 0 };
    flags |= if doc.header.script_class.is_some() {
        SCRIPT_CLASS
    } else {
        0
    };
    h.u32(flags);
    h.u64(
        doc.header
            .uid
            .as_ref()
            .map_or(u64::MAX, |u| uid_number(u) as u64),
    );
    if let Some(class) = &doc.header.script_class {
        h.string(class);
    }
    (0..11).for_each(|_| h.u32(0));
    h.u32(w.strings.len() as u32);
    for s in &w.strings {
        h.string(s);
    }
    h.u32(doc.ext_resources.len() as u32);
    for e in &doc.ext_resources {
        h.string(&e.type_name);
        h.string(e.path.as_str());
        h.u64(e.uid.as_ref().map_or(u64::MAX, |u| uid_number(u) as u64));
    }
    h.u32(bodies.len() as u32);
    let table_end = h.out.len()
        + bodies
            .iter()
            .map(|(p, _)| 4 + p.len() + 1 + 8)
            .sum::<usize>();
    let mut offset = table_end;
    for (path, body) in &bodies {
        h.string(path);
        h.u64(offset as u64);
        offset += body.len();
    }
    assert_eq!(h.out.len(), table_end);
    for (_, body) in bodies {
        h.out.extend(body);
    }
    h.out
}

/// The (key, value) pairs of a property list, without source spans.
fn pairs(ps: &[concordia_import_godot::text::Property]) -> Vec<(&str, &V)> {
    ps.iter().map(|p| (p.key.as_str(), &p.value)).collect()
}

/// Two documents hold the same header, resources and values (spans aside).
fn assert_same(a: &ResourceDocument, b: &ResourceDocument) {
    assert_eq!(a.header.kind, b.header.kind);
    assert_eq!(a.header.uid, b.header.uid);
    assert_eq!(a.header.resource_type, b.header.resource_type);
    assert_eq!(a.header.script_class, b.header.script_class);
    let ext = |d: &ResourceDocument| -> Vec<(String, String, Option<Uid>)> {
        d.ext_resources
            .iter()
            .map(|e| (e.type_name.clone(), e.path.to_string(), e.uid.clone()))
            .collect()
    };
    assert_eq!(ext(a), ext(b));
    assert_eq!(a.sub_resources.len(), b.sub_resources.len());
    for (x, y) in a.sub_resources.iter().zip(&b.sub_resources) {
        assert_eq!((&x.id, &x.type_name), (&y.id, &y.type_name));
        assert_eq!(pairs(&x.properties), pairs(&y.properties));
    }
    assert_eq!(
        pairs(&a.resource.as_ref().unwrap().properties),
        pairs(&b.resource.as_ref().unwrap().properties)
    );
}

/// An `ArrayMesh` `.tres` with one material and two surfaces (plain and compressed).
fn mesh_tres() -> String {
    format!(
        "[gd_resource type=\"ArrayMesh\" load_steps=2 format=3 uid=\"uid://b7x2kq4m0d\"]\n\n\
         [sub_resource type=\"StandardMaterial3D\" id=\"Green\"]\nalbedo_color = Color(0, 1, 0, 1)\n\n\
         [resource]\nresource_name = \"pile\"\n_surfaces = [{}, {}]\nblend_shape_mode = 0\n",
        plain_surface(Some("Green")),
        compressed_surface()
    )
}

/// A resource touching the other variant kinds and tables: an external resource with a uid,
/// a script class, a node path, nested containers, packed arrays and a 64-bit integer.
const MIXED_TRES: &str = r#"[gd_resource type="Resource" script_class="Loot" load_steps=3 format=3 uid="uid://cq0ab"]

[ext_resource type="Script" uid="uid://d1x" path="res://loot.gd" id="1"]

[sub_resource type="Curve" id="Curve_a"]
point_count = 2
bake_resolution = 7

[resource]
script = ExtResource("1")
name = &"coins"
title = "Gold ✓"
target = NodePath("../Hero/Arm:position:x")
absolute = NodePath("/root/Main")
curve = SubResource("Curve_a")
flags = [true, false, null, 3, 3000000000, 0.5, 0.1]
table = {"a": Vector3(1, 2, 3), 2: Color(1, 0.5, 0.25, 1)}
ids = PackedInt32Array(1, -2, 3)
weights = PackedFloat32Array(0.5, 1)
names = PackedStringArray("x", "")
points = PackedVector3Array(1, 2, 3, 4, 5, 6)
box = AABB(0, 0, 0, 1, 2, 3)
turn = Quaternion(0, 0, 0, 1)
size = Vector2(2, 3)
pose = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 4, 5, 6)
"#;

#[test]
fn a_binary_array_mesh_reads_as_the_same_document_as_its_tres() {
    let text = ResourceDocument::parse(&mesh_tres()).unwrap();
    // The binary saver writes `script = null`, which the text saver leaves out.
    let saved = ResourceDocument::parse(&format!("{}script = null\n", mesh_tres())).unwrap();
    let bytes = to_res(&saved, false);
    assert!(is_binary(&bytes));
    let binary = ResourceDocument::from_bytes(&bytes).unwrap();
    assert_same(&text, &binary);
    assert_eq!(
        binary.header.uid.as_ref().unwrap().to_text(),
        "uid://b7x2kq4m0d"
    );
}

#[test]
fn every_variant_kind_and_table_round_trips_in_32_and_64_bit_reals() {
    let text = ResourceDocument::parse(MIXED_TRES).unwrap();
    for real64 in [false, true] {
        let binary = ResourceDocument::from_bytes(&to_res(&text, real64)).unwrap();
        assert_same(&text, &binary);
    }
}

/// A scene whose `MeshInstance3D` draws the mesh file `mesh`.
fn mesh_scene(mesh: &str) -> String {
    format!(
        "[gd_scene load_steps=2 format=3]\n\n[ext_resource type=\"ArrayMesh\" path=\"res://{mesh}\" id=\"1_m\"]\n\n\
         [node name=\"Root\" type=\"Node3D\"]\n\n[node name=\"Pile\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = ExtResource(\"1_m\")\n"
    )
}

fn mesh_geometry(doc: &IxDocument, file: &str) -> IxMeshGeometry {
    let id = format!("godot:res://{file}");
    doc.meshes
        .iter()
        .find(|m| m.id.as_str() == id)
        .unwrap_or_else(|| {
            panic!(
                "no mesh {id}: {:?}; report {:#?}",
                doc.meshes.iter().map(|m| &m.id).collect::<Vec<_>>(),
                doc.report.entries
            )
        })
        .geometry
        .clone()
}

#[test]
fn a_mesh_instance_draws_a_binary_res_mesh_like_the_tres() {
    let tres = mesh_tres();
    let res = to_res(&ResourceDocument::parse(&tres).unwrap(), false);
    let text = Project::new();
    text.write("meshes/pile.tres", &tres);
    text.write("scenes/a.tscn", &mesh_scene("meshes/pile.tres"));
    let binary = Project::new();
    binary.bytes("meshes/pile.res", &res);
    binary.write("scenes/a.tscn", &mesh_scene("meshes/pile.res"));
    let (a, b) = (text.read(), binary.read());
    assert_eq!(
        mesh_geometry(&a, "meshes/pile.tres"),
        mesh_geometry(&b, "meshes/pile.res")
    );
    let mesh_problems = |d: &IxDocument| {
        d.report
            .entries
            .iter()
            .filter(|e| e.severity != Severity::Info && e.feature.starts_with("mesh"))
            .count()
    };
    assert_eq!(
        mesh_problems(&b),
        mesh_problems(&a),
        "{:#?}",
        b.report.entries
    );
}

#[test]
fn the_uid_scan_reads_a_binary_resource_header() {
    let p = Project::new();
    let res = to_res(&ResourceDocument::parse(&mesh_tres()).unwrap(), false);
    p.bytes("meshes/pile.res", &res);
    let scan = UidIndex::scan(p.path()).unwrap();
    assert!(scan.issues.is_empty(), "{:?}", scan.issues);
    let uid = Uid::parse("uid://b7x2kq4m0d").unwrap().unwrap();
    assert_eq!(
        scan.index.get(&uid).unwrap().as_str(),
        "res://meshes/pile.res"
    );
}

#[test]
fn uids_spell_in_godots_base_34_digits() {
    assert_eq!(Uid::from_id(0).unwrap().to_text(), "uid://a");
    assert_eq!(Uid::from_id(34).unwrap().to_text(), "uid://ba");
    assert_eq!(Uid::from_id(33).unwrap().to_text(), "uid://8");
    assert_eq!(Uid::from_id(-1), None);
    let uid = Uid::parse("uid://b7x2kq4m0d").unwrap().unwrap();
    assert_eq!(Uid::from_id(uid_number(&uid)), Some(uid));
}

#[test]
fn every_truncation_of_a_binary_resource_is_an_error_not_a_panic() {
    let bytes = to_res(&ResourceDocument::parse(MIXED_TRES).unwrap(), false);
    for len in 0..bytes.len() {
        assert!(
            ResourceDocument::from_bytes(&bytes[..len]).is_err(),
            "{len} of {} bytes read",
            bytes.len()
        );
    }
}

#[test]
fn corrupt_binary_resources_are_errors_not_panics() {
    let good = to_res(&ResourceDocument::parse(MIXED_TRES).unwrap(), false);
    // Flipping any single byte never panics (and never allocates wildly).
    for i in 4..good.len() {
        for flip in [0xFF, 0x80] {
            let mut bad = good.clone();
            bad[i] ^= flip;
            let _ = ResourceDocument::from_bytes(&bad);
        }
    }
    // Pseudo-random garbage after the magic.
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..200 {
        let mut bytes = b"RSRC".to_vec();
        for _ in 0..256 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            bytes.push(seed as u8);
        }
        assert!(ResourceDocument::from_bytes(&bytes).is_err());
    }
}

#[test]
fn unsupported_binary_variants_and_layouts_say_why() {
    let message = |bytes: &[u8]| ResourceDocument::from_bytes(bytes).unwrap_err().to_string();
    let mut compressed = b"RSCC".to_vec();
    compressed.extend([0; 32]);
    assert!(message(&compressed).contains("compressed (RSCC)"));
    let mut big = to_res(&ResourceDocument::parse(MIXED_TRES).unwrap(), false);
    big[4] = 1;
    assert!(message(&big).contains("big-endian"));
    let mut newer = to_res(&ResourceDocument::parse(MIXED_TRES).unwrap(), false);
    newer[20] = 99;
    assert!(message(&newer).contains("format 99"));
    // A variant tag Godot 4 never writes, as the main resource's only property.
    let doc =
        ResourceDocument::parse("[gd_resource type=\"Resource\" format=3]\n\n[resource]\nx = 1\n")
            .unwrap();
    let mut bytes = to_res(&doc, false);
    let tag = bytes.len() - 8;
    assert_eq!(&bytes[tag..tag + 4], &3u32.to_le_bytes());
    bytes[tag..tag + 4].copy_from_slice(&25u32.to_le_bytes());
    let why = message(&bytes);
    assert!(
        why.contains("variant type 25") && why.contains("\"x\""),
        "{why}"
    );
    assert!(parse_binary(b"[gd_resource]").is_err());
}
