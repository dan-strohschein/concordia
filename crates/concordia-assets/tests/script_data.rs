//! M21 21.34: gameplay scripts read data documents at run time (Unreal's data assets loaded
//! through `UAssetManager` by soft object path; Godot's `load("res://….tres")` of a custom
//! `Resource`). Each play world gets the assets module's data service; it answers by project
//! path or by the path a document was imported from, and refuses bad references with a reason.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use concordia_api::EngineModule;
use concordia_assets::{
    ASSET_INDEX_ENTRY, AssetEntry, AssetKind, AssetRef, AssetRegistryDoc, AssetsModule,
    DATA_DOC_VERSION, DataDoc, DataValue, MeshData, PackEntries, PackSource, PackedAsset,
    PackedAssets, REGISTRY_FILE, REGISTRY_VERSION, ScriptData, artifact_entry, write_data_doc,
    write_registry,
};
use concordia_core::id::AssetId;
use concordia_script_protocol::query::DataService;
use concordia_script_protocol::{HostWorld, QueryServices, WorldQuery};
use concordia_terra::World;

fn doc(ty: &str, source: Option<&str>, damage: i64) -> DataDoc {
    DataDoc {
        version: DATA_DOC_VERSION,
        r#type: ty.into(),
        source: source.map(str::to_owned),
        fields: BTreeMap::from([
            ("damage".to_owned(), DataValue::Int(damage)),
            (
                "tags".to_owned(),
                DataValue::List(vec![DataValue::Text("edge".into())]),
            ),
        ]),
    }
}

fn write(root: &Path, path: &str, d: &DataDoc) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, write_data_doc(d).unwrap()).unwrap();
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "port/data/sword.data.ron",
        &doc("ItemData", Some("godot:res://items/sword.tres"), 12),
    );
    write(
        root,
        "port/data/axe.data.ron",
        &doc("ItemData", Some("godot:res://items/axe.tres"), 20),
    );
    write(root, "tables/hand.data.ron", &doc("ItemData", None, 3));
    dir
}

#[test]
fn a_script_loads_a_data_document_by_its_project_path() {
    let p = project();
    let service = ScriptData::new(p.path());
    let got = service.data("tables/hand.data.ron").unwrap();
    assert_eq!(got, doc("ItemData", None, 3));
    let sword = service.data("port/data/sword.data.ron").unwrap();
    assert_eq!(sword.fields["damage"], DataValue::Int(12));
}

#[test]
fn a_script_loads_a_data_document_by_its_source_path() {
    let p = project();
    let service = ScriptData::new(p.path());
    for reference in [
        "res://items/sword.tres",
        "godot:res://items/sword.tres",
        "items/sword.tres",
        " res://items/sword.tres ",
    ] {
        let got = service.data(reference).unwrap();
        assert_eq!(
            got.source.as_deref(),
            Some("godot:res://items/sword.tres"),
            "{reference}"
        );
        assert_eq!(got.fields["damage"], DataValue::Int(12), "{reference}");
    }
    assert_eq!(
        service.data("res://items/axe.tres").unwrap().fields["damage"],
        DataValue::Int(20)
    );
}

#[test]
fn typed_reads_decode_the_fields_a_struct_names() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Item {
        damage: i64,
        tags: Vec<String>,
    }
    let p = project();
    let service = ScriptData::new(p.path());
    let item: Item = service
        .data("res://items/axe.tres")
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(
        item,
        Item {
            damage: 20,
            tags: vec!["edge".into()]
        }
    );
    #[derive(serde::Deserialize, Debug)]
    #[allow(dead_code)]
    struct Wrong {
        damage: String,
    }
    let err = service
        .data("res://items/axe.tres")
        .unwrap()
        .decode::<Wrong>()
        .unwrap_err()
        .to_string();
    assert!(err.contains("ItemData"), "{err}");
}

#[test]
fn reads_are_kept_for_the_session() {
    let p = project();
    let service = ScriptData::new(p.path());
    let first = service.data("res://items/sword.tres").unwrap();
    write(
        p.path(),
        "port/data/sword.data.ron",
        &doc("ItemData", Some("godot:res://items/sword.tres"), 99),
    );
    assert_eq!(
        service.data("port/data/sword.data.ron").unwrap(),
        first,
        "content is fixed during play: the session keeps what it read"
    );
}

#[test]
fn bad_references_are_refused_with_a_reason() {
    let p = project();
    let service = ScriptData::new(p.path());
    let missing = service.data("res://items/bow.tres").unwrap_err();
    assert!(missing.contains("res://items/bow.tres"), "{missing}");
    let no_file = service.data("port/data/bow.data.ron").unwrap_err();
    assert!(no_file.contains("port/data/bow.data.ron"), "{no_file}");
    assert!(service.data("").is_err());
    assert!(service.data("   ").is_err());
    let escape = service.data("../outside.data.ron").unwrap_err();
    assert!(!escape.is_empty());
    assert!(service.data("/abs/x.data.ron").is_err());
    std::fs::write(p.path().join("broken.data.ron"), "not ron").unwrap();
    let broken = service.data("broken.data.ron").unwrap_err();
    assert!(broken.contains("broken.data.ron"), "{broken}");
    assert_eq!(
        service.data("res://items/sword.tres").unwrap().fields["damage"],
        DataValue::Int(12),
        "a broken document doesn't hide the others"
    );
}

#[test]
fn a_source_two_documents_share_is_ambiguous() {
    let p = project();
    write(
        p.path(),
        "old/sword.data.ron",
        &doc("ItemData", Some("godot:res://items/sword.tres"), 1),
    );
    let service = ScriptData::new(p.path());
    let err = service.data("res://items/sword.tres").unwrap_err();
    assert!(
        err.contains("old/sword.data.ron") && err.contains("port/data/sword.data.ron"),
        "{err}"
    );
    assert_eq!(
        service.data("old/sword.data.ron").unwrap().fields["damage"],
        DataValue::Int(1),
        "the path still loads it"
    );
}

#[test]
fn every_play_world_gets_the_data_service() {
    let p = project();
    let module = AssetsModule::new(p.path());
    let mut world = World::new();
    module.start_play(&mut world).unwrap();
    let services = world.resource::<QueryServices>().cloned().unwrap();
    assert!(services.data.is_some() && services.textures.is_some());
    let host = HostWorld {
        services,
        ..HostWorld::default()
    };
    assert_eq!(
        host.data("res://items/sword.tres").unwrap().r#type,
        "ItemData"
    );
    let none = HostWorld::default()
        .data("res://items/sword.tres")
        .unwrap_err();
    assert!(none.contains("[assets]"), "{none}");
}

/// A package's entries, by name.
struct Entries(BTreeMap<String, Vec<u8>>);

impl PackEntries for Entries {
    fn entry(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.get(name).cloned())
    }
}

/// A package of one asset, `packed` under `id`, with its artifacts' `entries`.
fn pack(id: AssetId, packed: PackedAsset, entries: &[(String, Vec<u8>)]) -> Arc<PackSource> {
    let index = PackedAssets {
        assets: BTreeMap::from([(id, packed)]),
    };
    let mut all: BTreeMap<_, _> = entries.iter().cloned().collect();
    all.insert(ASSET_INDEX_ENTRY.to_owned(), index.encode().unwrap());
    Arc::new(PackSource::open(Box::new(Entries(all))).unwrap())
}

/// A packaged game registers no model importers: a script still reads a model's meshes.
#[test]
fn a_packaged_games_script_reads_a_models_meshes_without_its_importer() {
    let dir = tempfile::tempdir().unwrap();
    let id: AssetId = "0193a1c2-7e40-7000-8000-000000000003".parse().unwrap();
    let part = "mesh/oak/0";
    let packed = PackedAsset {
        path: "imported/oak.glb".into(),
        artifacts: BTreeMap::from([(part.to_owned(), AssetKind::Mesh)]),
        sub_assets: BTreeMap::from([(part.to_owned(), id)]),
    };
    let mesh = MeshData {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        indices: vec![0, 1, 2],
        ..MeshData::default()
    };
    let entry = (
        artifact_entry(id, part),
        postcard::to_allocvec(&mesh).unwrap(),
    );
    let module = AssetsModule::new(dir.path()).with_pack(pack(id, packed, &[entry]));
    let mut world = World::new();
    module.start_play(&mut world).unwrap();
    let meshes = world.resource::<QueryServices>().unwrap().meshes.clone();
    let model = AssetRef::Asset { id, sub: None };
    let info = meshes.unwrap().mesh(&model).unwrap();
    assert_eq!(info.surfaces.len(), 1);
    assert_eq!(info.surfaces[0].vertices, 3);
}

/// A packaged game ships no import sidecars: a script's asset, named by its project path or by
/// what it was imported from, is found in the package's index.
#[test]
fn a_packaged_games_script_finds_an_asset_without_its_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let path = "imported/audio/hover.ogg";
    let entry = AssetEntry {
        source: "godot:res://audio/hover.ogg".into(),
        path: path.into(),
        class: "Audio".into(),
    };
    let registry = AssetRegistryDoc {
        version: REGISTRY_VERSION,
        entries: vec![entry],
    };
    std::fs::create_dir_all(dir.path().join("imported")).unwrap();
    std::fs::write(
        dir.path().join("imported").join(REGISTRY_FILE),
        write_registry(&registry).unwrap(),
    )
    .unwrap();
    let id: AssetId = "0193a1c2-7e40-7000-8000-000000000002".parse().unwrap();
    let packed = PackedAsset {
        path: path.into(),
        ..PackedAsset::default()
    };
    let service = ScriptData::new(dir.path()).with_pack(pack(id, packed, &[]));
    let found = AssetRef::Asset { id, sub: None };
    assert_eq!(service.asset_ref("res://audio/hover.ogg").unwrap(), found);
    assert_eq!(service.asset_ref(path).unwrap(), found);
    let err = service.asset_ref("imported/audio/gone.ogg").unwrap_err();
    assert!(err.contains("not in the package"), "{err}");
}

#[test]
fn hundreds_of_documents_index_quickly() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..400 {
        write(
            dir.path(),
            &format!("port/data/item_{i}.data.ron"),
            &doc(
                "ItemData",
                Some(&format!("godot:res://items/item_{i}.tres")),
                i,
            ),
        );
    }
    let service = ScriptData::new(dir.path());
    let start = std::time::Instant::now();
    assert_eq!(
        service.data("res://items/item_399.tres").unwrap().fields["damage"],
        DataValue::Int(399)
    );
    let first = start.elapsed();
    let start = std::time::Instant::now();
    for i in 0..400 {
        service.data(&format!("res://items/item_{i}.tres")).unwrap();
    }
    let rest = start.elapsed();
    assert!(
        first < std::time::Duration::from_secs(5),
        "indexing 400 documents took {first:?}"
    );
    assert!(
        rest < std::time::Duration::from_secs(1),
        "400 kept reads took {rest:?}"
    );
}
