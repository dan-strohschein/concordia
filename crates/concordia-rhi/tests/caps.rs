//! Device capabilities and the M1 requirement check (M1 phase 1.2a).

use concordia_rhi::{Backend, CapsMask, Requirement, RhiCaps, SampleCount, TimestampGranularity};

fn metal_caps() -> RhiCaps {
    RhiCaps {
        backend: Backend::Metal,
        device_name: "Test GPU".into(),
        unified_memory: true,
        msaa_sample_counts: vec![SampleCount::X1, SampleCount::X4],
        bindless: true,
        mesh_shaders: true,
        object_shaders: true,
        ray_tracing: true,
        hw_ray_tracing: true,
        metalfx_temporal: true,
        depth_resolve_min: true,
        fragment_atomics: true,
        max_render_extent: 16_384,
        max_texture_3d: 2048,
        timestamp_granularity: TimestampGranularity::StageBoundary,
        max_mesh_output_vertices: 256,
        max_mesh_output_primitives: 512,
        max_buffer_bytes: 1 << 30,
        max_bindless_textures: 16_384,
        max_bindless_buffers: 16_384,
        feature_sets: vec!["apple9".into(), "metal3".into()],
    }
}

#[test]
fn complete_device_meets_m1_requirements() {
    assert_eq!(metal_caps().missing(Requirement::M1), Vec::<String>::new());
}

#[test]
fn missing_msaa4_and_bindless_are_both_reported() {
    let mut caps = metal_caps();
    caps.msaa_sample_counts = vec![SampleCount::X1];
    caps.bindless = false;
    let missing = caps.missing(Requirement::M1);
    assert_eq!(missing.len(), 2, "{missing:?}");
    assert!(missing.iter().any(|m| m.contains("4x MSAA")), "{missing:?}");
    assert!(
        missing.iter().any(|m| m.contains("bindless")),
        "{missing:?}"
    );
}

#[test]
fn requirement_m1_names_the_backends_bindless_features() {
    let mut caps = metal_caps();
    caps.bindless = false;
    let metal = caps.missing(Requirement::M1);
    assert!(metal[0].contains("argument buffers tier 2"), "{metal:?}");
    caps.backend = concordia_rhi::Backend::Vulkan;
    let vulkan = caps.missing(Requirement::M1);
    assert!(
        vulkan[0].contains("descriptor indexing") && vulkan[0].contains("buffer device addresses"),
        "{vulkan:?}"
    );
}

#[test]
fn caps_serialize_with_lowercase_backend_and_numeric_sample_counts() {
    let json = serde_json::to_value(metal_caps()).unwrap();
    assert_eq!(json["backend"], "metal");
    assert_eq!(json["msaa_sample_counts"], serde_json::json!([1, 4]));
    let back: RhiCaps = serde_json::from_value(json).unwrap();
    assert_eq!(back, metal_caps());
}

#[test]
fn sample_count_rejects_non_power_of_two_counts() {
    assert_eq!(SampleCount::new(4), Some(SampleCount::X4));
    assert_eq!(SampleCount::new(3), None);
    assert_eq!(SampleCount::new(0), None);
    assert!(serde_json::from_value::<SampleCount>(serde_json::json!(3)).is_err());
}

#[test]
fn empty_mask_changes_nothing() {
    assert_eq!(metal_caps().masked(&CapsMask::default()), metal_caps());
}

#[test]
fn masking_mesh_shaders_hides_object_shaders_and_output_limits() {
    let mask = CapsMask {
        mesh_shaders: true,
        ..CapsMask::default()
    };
    let caps = metal_caps().masked(&mask);
    assert!(!caps.mesh_shaders && !caps.object_shaders);
    assert_eq!(
        (
            caps.max_mesh_output_vertices,
            caps.max_mesh_output_primitives
        ),
        (0, 0)
    );
    assert!(
        caps.ray_tracing && caps.hw_ray_tracing,
        "only mesh shaders are hidden"
    );
}

#[test]
fn masking_the_ray_tracing_api_hides_hardware_ray_tracing() {
    let mask = CapsMask {
        ray_tracing: true,
        ..CapsMask::default()
    };
    let caps = metal_caps().masked(&mask);
    assert!(!caps.ray_tracing && !caps.hw_ray_tracing);
    let hw_only = metal_caps().masked(&CapsMask {
        hw_ray_tracing: true,
        ..CapsMask::default()
    });
    assert!(hw_only.ray_tracing && !hw_only.hw_ray_tracing);
}

#[test]
fn masking_timestamps_keeps_whole_submission_timing_only() {
    let mask = CapsMask {
        timestamps: true,
        metalfx_temporal: true,
        ..CapsMask::default()
    };
    let caps = metal_caps().masked(&mask);
    assert_eq!(
        caps.timestamp_granularity,
        TimestampGranularity::CommandBuffer
    );
    assert!(!caps.timestamp_granularity.times_passes());
    assert!(!caps.metalfx_temporal);
    let mut none = metal_caps();
    none.timestamp_granularity = TimestampGranularity::None;
    assert_eq!(
        none.masked(&mask).timestamp_granularity,
        TimestampGranularity::None,
        "masking never adds a capability"
    );
}

/// Masking min depth resolves (M4 4.4b) lets one machine test the renderer without occlusion
/// culling; caps recorded before 4.4b read as having none.
#[test]
fn masking_depth_resolve_min_hides_it() {
    let caps = metal_caps();
    assert!(caps.depth_resolve_min);
    let mask = CapsMask {
        depth_resolve_min: true,
        ..CapsMask::default()
    };
    let masked = caps.masked(&mask);
    assert!(!masked.depth_resolve_min);
    assert_eq!(
        RhiCaps {
            depth_resolve_min: caps.depth_resolve_min,
            ..masked
        },
        caps,
        "nothing else changes"
    );
    let mut json = serde_json::to_value(&caps).unwrap();
    json.as_object_mut().unwrap().remove("depth_resolve_min");
    let old: RhiCaps = serde_json::from_value(json).unwrap();
    assert!(!old.depth_resolve_min);
}

/// Masking fragment atomics or attachment-less passes (M4 4.7a) lets one machine test the CSM
/// fallback; caps recorded before 4.7a read as having neither.
#[test]
fn masking_fragment_atomics_and_attachmentless_passes_hides_them() {
    let caps = metal_caps();
    let atomics = caps.masked(&CapsMask {
        fragment_atomics: true,
        ..CapsMask::default()
    });
    assert!(!atomics.fragment_atomics);
    assert_eq!(atomics.max_render_extent, caps.max_render_extent);
    let passes = caps.masked(&CapsMask {
        attachmentless_passes: true,
        ..CapsMask::default()
    });
    assert_eq!(passes.max_render_extent, 0);
    assert!(passes.fragment_atomics);
    let mut json = serde_json::to_value(&caps).unwrap();
    let fields = json.as_object_mut().unwrap();
    fields.remove("fragment_atomics");
    fields.remove("max_render_extent");
    let old: RhiCaps = serde_json::from_value(json).unwrap();
    assert!(!old.fragment_atomics);
    assert_eq!(old.max_render_extent, 0);
}

#[test]
fn caps_mask_rejects_unknown_features() {
    let err = serde_json::from_value::<CapsMask>(serde_json::json!({"mesh_shader": true}));
    assert!(err.is_err());
}

#[test]
fn backend_names_round_trip_and_match_serde() {
    for backend in Backend::ALL {
        let name = backend.as_str();
        assert_eq!(name.parse::<Backend>().unwrap(), backend);
        assert_eq!(
            serde_json::to_string(&backend).unwrap(),
            format!("\"{name}\"")
        );
        assert_eq!(backend.to_string(), name);
    }
    assert_eq!(Backend::ALL, [Backend::Metal, Backend::Vulkan]);
}

#[test]
fn unknown_backend_names_list_the_choices() {
    let err = "dx12".parse::<Backend>().unwrap_err().to_string();
    assert!(
        err.contains("dx12") && err.contains("metal") && err.contains("vulkan"),
        "{err}"
    );
    assert!("Metal".parse::<Backend>().is_err(), "names are lowercase");
}

/// M9 9.0b6: a mask from feature names (the `CONCORDIA_CAPS_MASK` form), comma-separated; unknown
/// names are errors naming the choices.
#[test]
fn caps_masks_parse_from_feature_names() {
    use concordia_rhi::CapsMask;
    assert_eq!(CapsMask::parse("").unwrap(), CapsMask::default());
    let mask = CapsMask::parse("ray_tracing, mesh_shaders").unwrap();
    assert!(mask.ray_tracing && mask.mesh_shaders && !mask.hw_ray_tracing);
    assert!(CapsMask::parse("hw_ray_tracing").unwrap().hw_ray_tracing);
    let err = CapsMask::parse("ray_tracing,warp_drive")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("warp_drive") && err.contains("ray_tracing"),
        "{err}"
    );
}

/// M9 9.10a2: `texture_3d` hides 3D textures (`max_texture_3d` 0), so a device that has them can
/// test what runs without them (Photon falls back to probe GI); nothing else changes.
#[test]
fn caps_mask_hides_3d_textures() {
    use concordia_rhi::CapsMask;
    let caps = metal_caps();
    assert!(caps.max_texture_3d > 0);
    let mask = CapsMask::parse("texture_3d").unwrap();
    assert!(mask.texture_3d && CapsMask::NAMES.contains(&"texture_3d"));
    let masked = caps.masked(&mask);
    assert_eq!(masked.max_texture_3d, 0);
    assert_eq!(
        RhiCaps {
            max_texture_3d: caps.max_texture_3d,
            ..masked
        },
        caps
    );
}

/// M9 9.0b3: a device refuses 3D textures past its `max_texture_3d` (0: none at all).
#[test]
fn textures_beyond_the_device_3d_limit_are_refused() {
    use concordia_rhi::{TextureDesc, TextureDimension, check};
    use std::num::NonZeroU32;
    let volume = |side: u32| TextureDesc {
        width: NonZeroU32::new(side).unwrap(),
        height: NonZeroU32::new(side).unwrap(),
        depth: NonZeroU32::new(side).unwrap(),
        dimension: TextureDimension::D3,
        ..TextureDesc::default()
    };
    let mut caps = metal_caps();
    caps.max_texture_3d = 256;
    assert!(check::texture_supported(&volume(256), &caps).is_ok());
    let err = check::texture_supported(&volume(257), &caps).unwrap_err();
    assert!(err.to_string().contains("256"), "{err}");
    caps.max_texture_3d = 0;
    assert!(check::texture_supported(&volume(1), &caps).is_err());
    assert!(
        check::texture_supported(&TextureDesc::default(), &caps).is_ok(),
        "2D is unaffected"
    );
}
