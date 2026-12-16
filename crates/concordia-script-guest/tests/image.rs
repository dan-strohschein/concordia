//! M21 21.29: CPU images for gameplay. `set_pixel`/`get_pixel` quantize and read back exactly as
//! Godot 4.7's `Image` (`tests/fixtures/godot_noise.json`, `quantize`); images become transient
//! textures and patches in the formats Godot samples them as, and imported textures become
//! images; bad sizes, data and coordinates are errors, never panics.

use concordia_script_guest::image::{ColorSpace, Image, ImageError, ImageFormat};
use concordia_script_guest::{PixelFormat, TextureImage};
use serde_json::Value;

/// Godot's `Image.Format` numbers for the formats the SDK has.
fn format(godot: i64) -> ImageFormat {
    match godot {
        0 => ImageFormat::L8,
        1 => ImageFormat::La8,
        2 => ImageFormat::R8,
        3 => ImageFormat::Rg8,
        4 => ImageFormat::Rgb8,
        5 => ImageFormat::Rgba8,
        8 => ImageFormat::Rf,
        11 => ImageFormat::Rgbaf,
        15 => ImageFormat::Rgbah,
        other => panic!("format {other} isn't in the SDK"),
    }
}

fn floats(v: &Value) -> [f32; 4] {
    [0, 1, 2, 3].map(|k| v[k].as_f64().unwrap() as f32)
}

#[test]
fn set_and_get_pixel_match_godot() {
    let oracle: Value = serde_json::from_str(include_str!("fixtures/godot_noise.json")).unwrap();
    let cases = oracle["quantize"].as_array().unwrap();
    assert_eq!(cases.len(), 36, "nine formats, four colours");
    for case in cases {
        let format = format(case["format"].as_i64().unwrap());
        let mut image = Image::new(1, 1, format).unwrap();
        image.set_pixel(0, 0, floats(&case["color"])).unwrap();
        let data: Vec<u8> = case["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_u64().unwrap() as u8)
            .collect();
        assert_eq!(image.data(), data.as_slice(), "{case}");
        let got = image.pixel(0, 0).unwrap().map(f32::to_bits);
        assert_eq!(got, floats(&case["pixel"]).map(f32::to_bits), "{case}");
    }
}

#[test]
fn fill_and_fill_rect_clip_to_the_image() {
    let mut image = Image::new(4, 3, ImageFormat::Rg8).unwrap();
    image.fill([0.5, 1.0, 0.0, 1.0]);
    image.fill_rect(2, 1, 10, 10, [0.0, 0.0, 0.0, 1.0]);
    image.fill_rect(-5, -5, 2, 2, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(image.pixel(1, 2).unwrap()[1], 1.0);
    assert_eq!(image.pixel(3, 2).unwrap()[0], 0.0);
    assert_eq!(
        &image.data()[..2],
        &[127, 255],
        "the off-image rect changed nothing"
    );
}

#[test]
fn bad_input_is_an_error() {
    assert_eq!(
        Image::new(0, 4, ImageFormat::L8),
        Err(ImageError::Size(0, 4))
    );
    assert!(Image::new(20000, 1, ImageFormat::L8).is_err());
    assert!(matches!(
        Image::from_data(2, 2, ImageFormat::Rgb8, vec![0; 11]),
        Err(ImageError::DataLength { expected: 12, .. })
    ));
    let mut image = Image::new(2, 2, ImageFormat::Rgba8).unwrap();
    assert!(image.pixel(2, 0).is_err());
    assert!(image.pixel(-1, 0).is_err());
    assert!(image.set_pixel(0, 9, [1.0; 4]).is_err());
    assert!(image.to_patch_rect(1, 1, 2, 1, ColorSpace::Linear).is_err());
    assert!(image.to_patch_rect(0, 0, 0, 1, ColorSpace::Linear).is_err());
}

#[test]
fn images_upload_as_godot_samples_them() {
    let mut l8 = Image::new(2, 1, ImageFormat::L8).unwrap();
    l8.set_pixel(1, 0, [0.4, 0.2, 0.0, 1.0]).unwrap();
    let t = l8.to_texture(ColorSpace::Linear).unwrap();
    assert_eq!(t.format, PixelFormat::Rgba8Linear);
    assert_eq!(t.bytes, [0, 0, 0, 255, 102, 102, 102, 255]);

    let r8 = Image::from_data(2, 1, ImageFormat::R8, vec![7, 9]).unwrap();
    let t = r8.to_texture(ColorSpace::Linear).unwrap();
    assert_eq!((t.format, t.bytes), (PixelFormat::R8, vec![7, 9]));

    let rgb = Image::from_data(1, 1, ImageFormat::Rgb8, vec![10, 20, 30]).unwrap();
    let t = rgb.to_texture(ColorSpace::Srgb).unwrap();
    assert_eq!(
        (t.format, t.bytes),
        (PixelFormat::Rgba8Srgb, vec![10, 20, 30, 255])
    );

    let mut rf = Image::new(1, 1, ImageFormat::Rf).unwrap();
    rf.set_pixel(0, 0, [2.5, 0.0, 0.0, 1.0]).unwrap();
    let t = rf.to_texture(ColorSpace::Srgb).unwrap();
    assert_eq!(t.format, PixelFormat::Rgba16Float, "floats stay linear");
    assert_eq!(t.bytes.len(), 8);
    assert_eq!(half_at(&t.bytes, 0), 2.5);
    assert_eq!(half_at(&t.bytes, 3), 1.0);
}

#[test]
fn a_patch_carries_only_its_rectangle() {
    let mut image = Image::new(4, 4, ImageFormat::Rg8).unwrap();
    image.set_pixel(2, 1, [1.0, 0.5, 0.0, 1.0]).unwrap();
    let p = image.to_patch_rect(2, 1, 2, 1, ColorSpace::Linear).unwrap();
    assert_eq!((p.x, p.y, p.width, p.height), (2, 1, 2, 1));
    assert_eq!(
        p.bytes,
        [255, 127, 0, 255, 0, 0, 0, 255],
        "0.5 truncates, as Godot 4.7"
    );
    let whole = image.to_patch(ColorSpace::Linear).unwrap();
    assert_eq!(whole.bytes.len(), 4 * 4 * 4);
}

#[test]
fn an_imported_texture_reads_as_an_image() {
    let texture = TextureImage {
        width: 2,
        height: 1,
        format: PixelFormat::Rgba8Srgb,
        bytes: vec![255, 0, 0, 255, 0, 51, 0, 128],
    };
    let image = Image::from_texture(&texture).unwrap();
    assert_eq!(image.format(), ImageFormat::Rgba8);
    assert_eq!(
        image.pixel(1, 0).unwrap()[1],
        0.2,
        "sRGB bytes read as stored, as Godot's"
    );
    let back = image.to_texture(ColorSpace::Srgb).unwrap();
    assert_eq!(
        back, texture,
        "an image round-trips to the texture it came from"
    );
    let short = TextureImage {
        bytes: vec![0; 3],
        ..texture
    };
    assert!(Image::from_texture(&short).is_err());
}

#[test]
fn an_image_survives_serialization_for_components() {
    let mut image = Image::new(3, 2, ImageFormat::La8).unwrap();
    image.set_pixel(2, 1, [0.3, 0.9, 0.1, 0.5]).unwrap();
    let json = serde_json::to_string(&image).unwrap();
    assert_eq!(serde_json::from_str::<Image>(&json).unwrap(), image);
}

/// A 512² RG8 mask edited texel by texel and uploaded whole each tick (the port's ground tracks)
/// stays far inside a frame, even unoptimized.
#[test]
fn a_mask_edit_and_upload_is_quick() {
    let mut image = Image::new(512, 512, ImageFormat::Rg8).unwrap();
    let started = std::time::Instant::now();
    for y in 0..512 {
        for x in 0..512 {
            let old = image.pixel(x, y).unwrap();
            image
                .set_pixel(x, y, [old[0] * 0.5 + 0.25, 0.5, 0.0, 1.0])
                .unwrap();
        }
    }
    let patch = image.to_patch(ColorSpace::Linear).unwrap();
    let took = started.elapsed();
    assert_eq!(patch.bytes.len(), 512 * 512 * 4);
    assert!(took < std::time::Duration::from_secs(3), "took {took:?}");
}

fn half_at(bytes: &[u8], i: usize) -> f32 {
    let bits = u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]);
    // Exact halves only: sign, exponent and mantissa of a normal half.
    let exp = i32::from((bits >> 10) & 0x1f) - 15;
    let mantissa = 1.0 + f32::from(bits & 0x3ff) / 1024.0;
    mantissa * 2f32.powi(exp)
}
