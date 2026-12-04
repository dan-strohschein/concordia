//! The image importer and DDC behaviour (M1 phase 1.4).

mod common;

use std::path::Path;

use common::Project;
use concordia_assets::{AssetRef, Sidecar, TextureFormat};

#[test]
fn png_imports_as_srgb_rgba8_with_a_full_mip_chain() {
    let mut p = Project::new();
    p.png("t.png", 16, 0);
    let id = p.db.import(Path::new("t.png")).unwrap().id;
    let tex =
        p.db.load_texture(&format!("asset:{id}").parse::<AssetRef>().unwrap())
            .unwrap();
    assert_eq!(
        (tex.width, tex.height, tex.format),
        (16, 16, TextureFormat::Rgba8Srgb)
    );
    let sizes: Vec<usize> = tex.mips.iter().map(Vec::len).collect();
    assert_eq!(sizes, [16 * 16 * 4, 8 * 8 * 4, 4 * 4 * 4, 2 * 2 * 4, 4]);
}

#[test]
fn settings_in_the_sidecar_change_the_import() {
    let mut p = Project::new();
    p.png("n.png", 4, 0);
    let id = p.db.import(Path::new("n.png")).unwrap().id;
    let sidecar = p.path("n.png.import.ron");
    let text = std::fs::read_to_string(&sidecar).unwrap();
    std::fs::write(
        &sidecar,
        text.replace("\"Srgb\"", "\"Linear\"")
            .replace("\"generate_mips\": true", "\"generate_mips\": false"),
    )
    .unwrap();
    let report = p.db.import(Path::new("n.png")).unwrap();
    assert!(!report.cached, "new settings, new key");
    let tex =
        p.db.load_texture(&format!("asset:{id}").parse().unwrap())
            .unwrap();
    assert_eq!(
        (tex.format, tex.mips.len()),
        (TextureFormat::Rgba8Linear, 1)
    );
}

#[test]
fn hdr_imports_as_rgba16_float() {
    let mut p = Project::new();
    let pixels: Vec<image::Rgb<f32>> = (0..64)
        .map(|i| image::Rgb([i as f32 * 0.25, 1.0, 4.0]))
        .collect();
    let file = std::fs::File::create(p.path("sky.hdr")).unwrap();
    image::codecs::hdr::HdrEncoder::new(file)
        .encode(&pixels, 8, 8)
        .unwrap();
    let id = p.db.import(Path::new("sky.hdr")).unwrap().id;
    let tex =
        p.db.load_texture(&format!("asset:{id}").parse().unwrap())
            .unwrap();
    assert_eq!((tex.format, tex.width), (TextureFormat::Rgba16Float, 8));
}

#[test]
fn missing_ddc_entry_triggers_reimport_not_error() {
    let mut p = Project::new();
    p.png("t.png", 8, 0);
    let id = p.db.import(Path::new("t.png")).unwrap().id;
    std::fs::remove_dir_all(p.path(".concordia/ddc")).unwrap();
    let tex =
        p.db.load_texture(&format!("asset:{id}").parse().unwrap())
            .unwrap();
    assert_eq!(tex.width, 8);
}

#[test]
fn import_is_deterministic() {
    let mut a = Project::new();
    let mut b = Project::new();
    a.png("t.png", 8, 3);
    b.png("t.png", 8, 3);
    let ta = a.db.import(Path::new("t.png")).unwrap();
    let tb = b.db.import(Path::new("t.png")).unwrap();
    let blob = |p: &Project, key: &str| {
        std::fs::read(p.path(".concordia/ddc").join(&key[..2]).join(key)).unwrap()
    };
    assert_eq!(ta.key, tb.key);
    assert_eq!(blob(&a, &ta.key.to_string()), blob(&b, &tb.key.to_string()));
}

#[test]
fn hot_reload_bumps_handle_generation_on_source_change() {
    let mut p = Project::new();
    p.png("t.png", 8, 0);
    let id = p.db.import(Path::new("t.png")).unwrap().id;
    let before = p.db.generation(id);
    p.png("t.png", 8, 200);
    let reloaded = p.db.on_files_changed(&[p.path("t.png")]);
    assert_eq!(reloaded, [id]);
    assert_eq!(p.db.generation(id), before + 1);
    assert!(p.db.on_files_changed(&[p.path("unrelated.txt")]).is_empty());
}

#[test]
fn importing_changed_content_bumps_the_generation_once() {
    let mut p = Project::new();
    p.png("t.png", 8, 0);
    let id = p.db.import(Path::new("t.png")).unwrap().id;
    let first = p.db.generation(id);
    p.db.import(Path::new("t.png")).unwrap();
    assert_eq!(p.db.generation(id), first, "unchanged content keeps it");
    p.png("t.png", 8, 90);
    p.db.import(Path::new("t.png")).unwrap();
    assert_eq!(p.db.generation(id), first + 1, "a direct import bumps it");
    p.png("t.png", 8, 180);
    p.db.on_files_changed(&[p.path("t.png")]);
    assert_eq!(p.db.generation(id), first + 2, "hot reload bumps it once");
}

#[test]
fn channel_map_swizzles_and_inverts_before_mips() {
    use concordia_assets::{ChannelMap, ChannelSource as Channel, ImageSettings, decode_image};
    let mut png = Vec::new();
    let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 40]));
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let settings = ImageSettings {
        channels: ChannelMap {
            swizzle: [Channel::B, Channel::G, Channel::R, Channel::One],
            invert: [false, true, false, false],
        },
        ..ImageSettings::default()
    };
    let tex = decode_image(&png, &settings).unwrap();
    assert_eq!(&tex.mips[0][..4], &[30, 235, 10, 255]);
    assert_eq!(tex.mips.last().unwrap()[..4], [30, 235, 10, 255]);
}

#[test]
fn identity_channel_map_is_omitted_from_image_settings() {
    use concordia_assets::ImageSettings;
    let json = serde_json::to_value(ImageSettings::default()).unwrap();
    assert!(json.get("channels").is_none(), "{json}");
}

#[test]
fn channel_map_on_an_hdr_image_is_refused() {
    let mut p = Project::new();
    let pixels: Vec<image::Rgb<f32>> = (0..64).map(|_| image::Rgb([1.0, 2.0, 3.0])).collect();
    let file = std::fs::File::create(p.path("sky.hdr")).unwrap();
    image::codecs::hdr::HdrEncoder::new(file)
        .encode(&pixels, 8, 8)
        .unwrap();
    let id = p.db.import(Path::new("sky.hdr")).unwrap().id;
    let mut sidecar = Sidecar::read(&Sidecar::path_for(&p.path("sky.hdr"))).unwrap();
    sidecar.settings["channels"] = serde_json::json!({
        "swizzle": ["R", "G", "B", "A"],
        "invert": [false, true, false, false],
    });
    sidecar
        .write(&Sidecar::path_for(&p.path("sky.hdr")))
        .unwrap();
    let err = p.db.import(Path::new("sky.hdr")).unwrap_err();
    assert!(err.to_string().contains("HDR"), "{err}");
    assert_eq!(sidecar.id, id);
}
