//! M21 21.29: gameplay scripts read imported textures (Unreal's `FImage` source data, Godot's
//! `Texture2D.get_image`). Each play world gets the assets module's texture service; it answers
//! with mip 0 of the baked import artifact, built-ins too, and refuses transient and unknown
//! references with a reason.

mod common;

use std::path::Path;

use common::Project;
use concordia_api::EngineModule;
use concordia_assets::{AssetRef, AssetsModule, ScriptTextures, TextureFormat};
use concordia_script_protocol::asset::PixelFormat;
use concordia_script_protocol::query::TextureService;
use concordia_script_protocol::{HostWorld, QueryServices, WorldQuery};
use concordia_terra::World;

fn imported(p: &mut Project, name: &str) -> String {
    p.png(name, 8, 40);
    let id = p.db.import(Path::new(name)).unwrap().id;
    format!("asset:{id}")
}

#[test]
fn a_script_reads_mip_0_of_an_imported_texture() {
    let mut p = Project::new();
    let reference = imported(&mut p, "masks/m.png");
    let want =
        p.db.load_texture(&reference.parse::<AssetRef>().unwrap())
            .unwrap();
    assert_eq!(want.format, TextureFormat::Rgba8Srgb);

    let service = ScriptTextures::new(AssetsModule::new(p.dir.path()));
    let got = service.texture(&reference).unwrap();
    assert_eq!((got.width, got.height), (8, 8));
    assert_eq!(got.format, PixelFormat::Rgba8Srgb);
    assert_eq!(
        got.bytes, want.mips[0],
        "the import's mip 0, bytes as baked"
    );
    assert_eq!(
        &got.bytes[4..8],
        &[8, 0, 40, 255],
        "texel (1, 0) of the source"
    );
}

#[test]
fn every_play_world_gets_the_texture_service() {
    let mut p = Project::new();
    let reference = imported(&mut p, "t.png");
    let module = AssetsModule::new(p.dir.path());
    let mut world = World::new();
    module.start_play(&mut world).unwrap();
    let services = world.resource::<QueryServices>().cloned().unwrap();
    assert!(services.textures.is_some());
    let host = HostWorld {
        services,
        paused: false,
        ..HostWorld::default()
    };
    assert_eq!(host.texture(&reference).unwrap().width, 8);
    assert_eq!(
        host.texture("builtin:texture/white").unwrap().bytes,
        [255, 255, 255, 255]
    );
}

#[test]
fn bad_references_are_refused_with_a_reason() {
    let p = Project::new();
    let service = ScriptTextures::new(AssetsModule::new(p.dir.path()));
    let transient = service.texture("transient:texture/1").unwrap_err();
    assert!(transient.contains("transient"), "{transient}");
    let unknown = service
        .texture("asset:00000000-0000-7000-8000-000000000000")
        .unwrap_err();
    assert!(!unknown.is_empty());
    assert!(service.texture("not a reference").is_err());
    assert!(
        service.texture("builtin:mesh/cube").is_err(),
        "not a texture"
    );
}

#[test]
fn without_the_assets_module_a_read_names_it() {
    let host = HostWorld::default();
    let e = host.texture("builtin:texture/white").unwrap_err();
    assert!(e.contains("[assets]"), "{e}");
}
