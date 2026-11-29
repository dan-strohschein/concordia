//! Caps from Vulkan probe records (pure; runs on every OS, M4 4.1v(a)).

use concordia_rhi::{Backend, Requirement, SampleCount, TimestampGranularity};
use concordia_rhi_vulkan::BINDLESS_CAPACITY;
use concordia_rhi_vulkan::record::{
    DeviceType, MeshRecord, ProbeRecord, RayRecord, ResolveMode, caps_from_record, choose,
};

fn lavapipe() -> ProbeRecord {
    serde_json::from_str(include_str!("fixtures/probes/lavapipe.probe.json"))
        .expect("fixture parses")
}

/// A real GPU (M8 8.12c): NVIDIA GeForce RTX 3090, driver 580.178.04, recorded 2026-11-28.
fn rtx3090() -> ProbeRecord {
    serde_json::from_str(include_str!("fixtures/probes/nvidia-rtx3090.probe.json"))
        .expect("fixture parses")
}

#[test]
fn rtx3090_meets_m1_with_mesh_shaders_and_discrete_memory() {
    let record = rtx3090();
    assert_eq!(record.device_type, DeviceType::Discrete);
    let caps = caps_from_record(&record);
    assert_eq!(caps.missing(Requirement::M1), Vec::<String>::new());
    assert!(
        caps.bindless && caps.mesh_shaders && caps.object_shaders,
        "{caps:?}"
    );
    assert!(caps.depth_resolve_min, "{caps:?}");
    assert!(!caps.unified_memory, "a discrete card has its own memory");
    assert_eq!(
        caps.timestamp_granularity,
        TimestampGranularity::DrawBoundary
    );
    assert_eq!(
        (caps.max_bindless_textures, caps.max_bindless_buffers),
        (BINDLESS_CAPACITY, BINDLESS_CAPACITY)
    );
    assert!(
        caps.ray_tracing && caps.hw_ray_tracing,
        "a GPU with ray queries traces in hardware: {caps:?}"
    );
}

/// On the machine both were recorded on, the engine opens the GPU, not lavapipe.
#[test]
fn the_rtx3090_is_chosen_over_lavapipe() {
    assert_eq!(choose(&[lavapipe(), rtx3090()]), Ok(1));
    assert_eq!(choose(&[rtx3090(), lavapipe()]), Ok(0));
}

#[test]
fn lavapipe_meets_m1_with_draw_boundary_timestamps() {
    let caps = caps_from_record(&lavapipe());
    assert_eq!(caps.backend, Backend::Vulkan);
    assert!(
        caps.bindless && caps.msaa_sample_counts.contains(&SampleCount::X4),
        "{caps:?}"
    );
    assert_eq!(caps.missing(Requirement::M1), Vec::<String>::new());
    assert_eq!(
        caps.timestamp_granularity,
        TimestampGranularity::DrawBoundary
    );
    assert_eq!(
        (caps.max_bindless_textures, caps.max_bindless_buffers),
        (BINDLESS_CAPACITY, BINDLESS_CAPACITY)
    );
    assert_eq!(
        caps.feature_sets,
        [
            "VK_EXT_mesh_shader",
            "VK_KHR_acceleration_structure",
            "VK_KHR_deferred_host_operations",
            "VK_KHR_ray_query",
            "VK_KHR_swapchain",
            "VK_KHR_swapchain_mutable_format",
            "vulkan1.4"
        ]
    );
    assert!(!caps.metalfx_temporal, "MetalFX is Metal's");
}

/// M9 9.0b1: ray queries need `VK_KHR_acceleration_structure`, `VK_KHR_ray_query`, their
/// prerequisite and the features; only a non-CPU device traces in hardware.
#[test]
fn vulkan_probe_reports_ray_queries_from_extensions() {
    let lavapipe = caps_from_record(&lavapipe());
    assert!(
        lavapipe.ray_tracing && !lavapipe.hw_ray_tracing,
        "lavapipe traces on the CPU: {lavapipe:?}"
    );
    let gpu = caps_from_record(&rtx3090());
    assert!(gpu.ray_tracing && gpu.hw_ray_tracing, "{gpu:?}");
    for extension in [
        "VK_KHR_acceleration_structure",
        "VK_KHR_ray_query",
        "VK_KHR_deferred_host_operations",
    ] {
        let mut record = rtx3090();
        record.extensions.retain(|e| e != extension);
        let caps = caps_from_record(&record);
        assert!(
            !caps.ray_tracing && !caps.hw_ray_tracing,
            "without {extension}"
        );
    }
    let lacks: [fn(&mut RayRecord); 3] = [
        |r| r.acceleration_structure = false,
        |r| r.ray_query = false,
        |r| r.acceleration_structure_update_after_bind = false,
    ];
    for (i, change) in lacks.into_iter().enumerate() {
        let mut record = rtx3090();
        change(record.ray.as_mut().unwrap());
        assert!(!caps_from_record(&record).ray_tracing, "feature change {i}");
    }
    let mut unusable = rtx3090();
    unusable.features.dynamic_rendering = false;
    assert!(!caps_from_record(&unusable).ray_tracing);
    // Records made before 9.0b1 have no `ray` field.
    let mut json: serde_json::Value = serde_json::to_value(rtx3090()).unwrap();
    json.as_object_mut().unwrap().remove("ray");
    let old: ProbeRecord = serde_json::from_value(json).unwrap();
    assert_eq!(old.ray, None);
    assert!(!caps_from_record(&old).ray_tracing);
}

#[test]
fn vulkan_caps_from_record_read_mesh_shader_properties() {
    let caps = caps_from_record(&lavapipe());
    assert!(caps.mesh_shaders && caps.object_shaders, "{caps:?}");
    assert_eq!(
        (
            caps.max_mesh_output_vertices,
            caps.max_mesh_output_primitives
        ),
        (256, 256)
    );
    let mut mesh_only = lavapipe();
    mesh_only.mesh.as_mut().unwrap().task_shader = false;
    let caps = caps_from_record(&mesh_only);
    assert!(caps.mesh_shaders && !caps.object_shaders);
}

#[test]
fn records_without_mesh_properties_have_no_mesh_shaders() {
    let mut record = lavapipe();
    record.mesh = None;
    let caps = caps_from_record(&record);
    assert!(!caps.mesh_shaders && !caps.object_shaders);
    assert_eq!(
        (
            caps.max_mesh_output_vertices,
            caps.max_mesh_output_primitives
        ),
        (0, 0)
    );
    // A 4.3a record has no `mesh` field.
    let mut json: serde_json::Value = serde_json::to_value(lavapipe()).unwrap();
    json.as_object_mut().unwrap().remove("mesh");
    let old: ProbeRecord = serde_json::from_value(json).unwrap();
    assert_eq!(old.mesh, None);
    let mut no_extension = lavapipe();
    no_extension
        .extensions
        .retain(|e| e != "VK_EXT_mesh_shader");
    assert!(!caps_from_record(&no_extension).mesh_shaders);
    let mut no_feature = lavapipe();
    no_feature.mesh.as_mut().unwrap().mesh_shader = false;
    assert!(!caps_from_record(&no_feature).mesh_shaders);
}

#[test]
fn mesh_limits_below_the_portable_minimum_withhold_mesh_shaders() {
    let shrink: [fn(&mut MeshRecord); 6] = [
        |m| m.max_payload_bytes = 16_383,
        |m| m.max_mesh_invocations = 127,
        |m| m.max_task_invocations = 127,
        |m| m.max_task_groups[1] = 65_534,
        |m| m.max_mesh_groups_total = (1 << 22) - 1,
        |m| m.max_output_primitives = 0,
    ];
    for (i, change) in shrink.into_iter().enumerate() {
        let mut record = lavapipe();
        change(record.mesh.as_mut().unwrap());
        assert!(!caps_from_record(&record).mesh_shaders, "change {i}");
    }
}

#[test]
fn missing_features_are_named_and_withhold_bindless() {
    let mut record = lavapipe();
    record.features.timeline_semaphore = false;
    record.features.descriptor_binding_partially_bound = false;
    assert_eq!(
        record.missing(),
        ["timelineSemaphore", "descriptorBindingPartiallyBound"]
    );
    let caps = caps_from_record(&record);
    assert!(!caps.bindless);
    assert!(caps.missing(Requirement::M1)[0].contains("descriptor indexing"));
}

#[test]
fn optional_anisotropy_is_not_required() {
    let mut record = lavapipe();
    record.features.sampler_anisotropy = false;
    assert!(record.missing().is_empty());
}

#[test]
fn old_apis_and_queueless_devices_are_refused() {
    let mut record = lavapipe();
    record.api_version = [1, 2, 198];
    record.graphics_compute_queue = false;
    assert_eq!(
        record.missing(),
        [
            "Vulkan 1.3 (the device reports 1.2)",
            "a graphics and compute queue"
        ]
    );
}

#[test]
fn timestamps_follow_the_queues_valid_bits() {
    let mut record = lavapipe();
    record.queue_timestamp_valid_bits = 0;
    assert_eq!(
        caps_from_record(&record).timestamp_granularity,
        TimestampGranularity::None
    );
}

#[test]
fn few_bindless_slots_withhold_bindless() {
    let mut record = lavapipe();
    record.max_per_stage_update_after_bind_storage_images = 4096;
    let caps = caps_from_record(&record);
    // The 3D tables take their 1024 of the set's descriptors first (M9 9.0b3).
    assert_eq!(
        caps.max_bindless_textures,
        4096 - concordia_rhi::BINDLESS_3D_CAPACITY
    );
    assert!(!caps.bindless);
}

#[test]
fn extensions_join_the_feature_sets_sorted() {
    let mut record = lavapipe();
    record.extensions = vec!["VK_KHR_ray_query".into(), "VK_EXT_mesh_shader".into()];
    assert_eq!(
        caps_from_record(&record).feature_sets,
        ["VK_EXT_mesh_shader", "VK_KHR_ray_query", "vulkan1.4"]
    );
}

#[test]
fn choose_prefers_usable_discrete_gpus() {
    let cpu = lavapipe();
    let mut gpu = lavapipe();
    gpu.device_type = DeviceType::Discrete;
    gpu.device_name = "discrete".into();
    let mut broken = gpu.clone();
    broken.features.dynamic_rendering = false;
    assert_eq!(choose(&[cpu.clone(), gpu.clone()]), Ok(1));
    assert_eq!(
        choose(&[broken.clone(), cpu.clone()]),
        Ok(1),
        "unusable devices are skipped"
    );
    assert_eq!(
        choose(&[cpu.clone(), cpu.clone()]),
        Ok(0),
        "ties keep enumeration order"
    );
    assert_eq!(choose(&[]), Err("no Vulkan physical devices".into()));
    let reasons = choose(&[broken]).unwrap_err();
    assert!(
        reasons.contains("discrete lacks dynamicRendering"),
        "{reasons}"
    );
}

#[test]
fn records_round_trip_through_json() {
    let record = lavapipe();
    let json = serde_json::to_string(&record).unwrap();
    assert_eq!(serde_json::from_str::<ProbeRecord>(&json).unwrap(), record);
}

/// Prints this machine's record, to re-record fixtures (`--run-ignored only --no-capture`).
#[test]
#[ignore = "prints the local device's probe record for fixtures"]
fn print_this_machines_probe_record() {
    match concordia_rhi_vulkan::probe_record() {
        Ok(record) => println!("{}", serde_json::to_string_pretty(&record).unwrap()),
        Err(e) => println!("no Vulkan device: {e}"),
    }
}

#[test]
fn slang_vertex_shaders_need_draw_parameters() {
    let mut record = lavapipe();
    record.features.shader_draw_parameters = false;
    assert_eq!(record.missing(), ["shaderDrawParameters"]);
}

/// Records list the instance's surface extensions (4.1v(b)); records made before they did still
/// read, with none.
#[test]
fn records_list_surface_extensions_and_older_ones_still_read() {
    let record = lavapipe();
    assert!(
        record
            .surface_extensions
            .contains(&"VK_EXT_headless_surface".to_owned()),
        "the fixture was recorded after 4.1v(b): {:?}",
        record.surface_extensions
    );
    // A 4.1v(a) record has no `surface_extensions` field.
    let mut json: serde_json::Value = serde_json::to_value(&record).unwrap();
    json.as_object_mut().unwrap().remove("surface_extensions");
    let old: ProbeRecord = serde_json::from_value(json).unwrap();
    assert!(old.surface_extensions.is_empty());
    assert_eq!(
        caps_from_record(&old),
        caps_from_record(&record),
        "caps don't depend on them"
    );
}

/// The renderer indexes bindless textures with per-pixel values (`NonUniformResourceIndex`), so
/// SPIR-V declares `SampledImageArrayNonUniformIndexing` (and storage images likewise): both are
/// required (4.1v(b), found on lavapipe under validation).
#[test]
fn bindless_textures_need_non_uniform_indexing() {
    let mut record = lavapipe();
    assert!(record.missing().is_empty(), "lavapipe has both");
    record
        .features
        .shader_sampled_image_array_non_uniform_indexing = false;
    record
        .features
        .shader_storage_image_array_non_uniform_indexing = false;
    assert_eq!(
        record.missing(),
        [
            "shaderSampledImageArrayNonUniformIndexing",
            "shaderStorageImageArrayNonUniformIndexing"
        ]
    );
}

/// Per-target write masks (M4 4.3b2) give attachments different blend states, which needs
/// `independentBlend` (Vulkan 1.0 core; every desktop GPU, lavapipe and MoltenVK have it).
#[test]
fn independent_blend_is_required() {
    let mut record = lavapipe();
    assert!(record.missing().is_empty());
    record.features.independent_blend = false;
    assert_eq!(record.missing(), ["independentBlend"]);
}

/// `supportedDepthResolveModes` (M4 4.4b) gives `depth_resolve_min` when it has the min mode on a
/// usable device; records made before 4.4b (the lavapipe fixture among them, re-recorded at M4's
/// end) read as having no modes.
#[test]
fn vulkan_caps_from_record_read_depth_resolve_modes() {
    // lavapipe resolves depth with sample zero only (recorded 2026-11-29).
    assert_eq!(lavapipe().depth_resolve_modes, [ResolveMode::SampleZero]);
    assert!(!caps_from_record(&lavapipe()).depth_resolve_min);
    // Records made before 4.4b have no field.
    let mut json: serde_json::Value = serde_json::to_value(lavapipe()).unwrap();
    json.as_object_mut().unwrap().remove("depth_resolve_modes");
    let old: ProbeRecord = serde_json::from_value(json).unwrap();
    assert!(old.depth_resolve_modes.is_empty());
    assert!(!caps_from_record(&old).depth_resolve_min);
    let mut record = lavapipe();
    record.depth_resolve_modes = vec![ResolveMode::SampleZero, ResolveMode::Min];
    assert!(caps_from_record(&record).depth_resolve_min);
    record.depth_resolve_modes = vec![
        ResolveMode::SampleZero,
        ResolveMode::Average,
        ResolveMode::Max,
    ];
    assert!(!caps_from_record(&record).depth_resolve_min);
    record.depth_resolve_modes = vec![ResolveMode::Min];
    record.features.dynamic_rendering = false;
    assert!(
        !caps_from_record(&record).depth_resolve_min,
        "unusable device"
    );
    let json = serde_json::to_value(ResolveMode::SampleZero).unwrap();
    assert_eq!(json, serde_json::json!("sample_zero"));
}

/// M9 9.0b3: 3D textures follow `maxImageDimension3D`, capped at the RHI's limit; records made
/// before 9.0b3 (no field) have none.
#[test]
fn vulkan_caps_take_3d_textures_from_the_record() {
    assert_eq!(caps_from_record(&rtx3090()).max_texture_3d, 2048);
    let mut small = rtx3090();
    small.max_image_dimension_3d = 256;
    assert_eq!(caps_from_record(&small).max_texture_3d, 256);
    let mut json: serde_json::Value = serde_json::to_value(rtx3090()).unwrap();
    json.as_object_mut()
        .unwrap()
        .remove("max_image_dimension_3d");
    let old: ProbeRecord = serde_json::from_value(json).unwrap();
    assert_eq!(caps_from_record(&old).max_texture_3d, 0);
    let mut unusable = rtx3090();
    unusable.features.dynamic_rendering = false;
    assert_eq!(caps_from_record(&unusable).max_texture_3d, 0);
}

/// The bindless texture sets hold the 2D and the 3D tables.
#[test]
fn bindless_needs_room_for_the_3d_tables() {
    let mut record = rtx3090();
    record.max_per_stage_update_after_bind_sampled_images =
        BINDLESS_CAPACITY + concordia_rhi::BINDLESS_3D_CAPACITY - 1;
    assert!(!caps_from_record(&record).bindless);
}
