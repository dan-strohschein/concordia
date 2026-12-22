//! Rust mirrors of shader structs match Slang's reflected layout.

use concordia_render::{
    BloomCompositePush, BloomPush, CompactPush, CullPush, DofPush, DrawPush, ExposurePush, HzbPush,
    MeshletPush, MotionBlurPush, ScanAddPush, ScanPush, ShadowMaterialPush, ShadowPush, TaskPush,
    TonemapPostPush, shader_dir,
};
use concordia_shaders::{
    CompileRequest, ShaderCompiler, ShaderStruct, Stage, Target, check_layout,
};

/// Checks `T` against the push constants of `forward.slang`'s vertex entry point `entry`.
fn check_push<T: ShaderStruct>(entry: &str) {
    check_push_in::<T>("forward.slang", entry, Stage::Vertex);
}

/// Checks `T` against the push constants of entry point `entry` of `file`.
fn check_push_in<T: ShaderStruct>(file: &str, entry: &str, stage: Stage) {
    let compiler = concordia_testkit::shaders::shader_compiler();
    for target in [Target::Msl, Target::SpirV] {
        let module = compiler
            .compile(&CompileRequest {
                path: shader_dir().join(file),
                entry: entry.into(),
                stage,
                target,
                defines: Default::default(),
                include_dirs: concordia_render::include_dirs(),
            })
            .unwrap();
        check_layout::<T>(&module.reflection.push.expect("push constants")).unwrap();
    }
}

#[test]
fn draw_push_matches_forward_slang() {
    check_push::<DrawPush>("vs");
    assert!(DrawPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
}

#[test]
fn shadow_push_matches_forward_slang() {
    check_push::<ShadowPush>("shadow_vs");
}

/// Cut-out and blended casters' push (M10 10.3).
#[test]
fn shadow_material_push_matches_forward_slang() {
    check_push::<ShadowMaterialPush>("shadow_material_vs");
}

#[test]
fn meshlet_push_matches_meshlet_slang() {
    check_push_in::<MeshletPush>("meshlet.slang", "meshlet_vs", Stage::Vertex);
    check_push_in::<MeshletPush>("meshlet.slang", "meshlet_shadow_vs", Stage::Vertex);
}

#[test]
fn cull_pushes_match_their_shaders() {
    check_push_in::<CullPush>("meshlet.slang", "meshlet_cull", Stage::Compute);
    check_push_in::<CompactPush>("meshlet.slang", "meshlet_compact", Stage::Compute);
    check_push_in::<ScanPush>("scan.slang", "scan_groups", Stage::Compute);
    check_push_in::<ScanAddPush>("scan.slang", "scan_add", Stage::Compute);
    check_push_in::<HzbPush>("hzb.slang", "hzb_build", Stage::Compute);
}

/// Every mesh stage's outputs fit Metal's mesh budget (M21 21.102: `VsOut`'s flat integers padded
/// it to 272 bytes, 34816 for 128 vertices, and Metal refused the forward mesh pipeline).
#[test]
fn metal_mesh_output_fits() {
    let compiler = concordia_testkit::shaders::shader_compiler();
    for entry in ["meshlet_mesh", "meshlet_shadow_mesh"] {
        let module = compiler
            .compile(&CompileRequest {
                path: shader_dir().join("meshlet.slang"),
                entry: entry.into(),
                stage: Stage::Mesh,
                target: Target::Msl,
                defines: Default::default(),
                include_dirs: concordia_render::include_dirs(),
            })
            .unwrap();
        let concordia_shaders::ShaderCode::Msl(msl) = &module.code else {
            panic!("{entry}: expected MSL");
        };
        let bytes = concordia_shaders::metal_mesh_bytes(msl).unwrap();
        assert!(
            bytes <= concordia_shaders::METAL_MAX_MESH_BYTES,
            "{entry}: {bytes} bytes over Metal's {}",
            concordia_shaders::METAL_MAX_MESH_BYTES
        );
    }
}

#[test]
fn task_push_matches_the_mesh_stages() {
    check_push_in::<TaskPush>("meshlet.slang", "meshlet_object", Stage::Amplification);
    check_push_in::<TaskPush>("meshlet.slang", "meshlet_mesh", Stage::Mesh);
    check_push_in::<TaskPush>("meshlet.slang", "meshlet_shadow_mesh", Stage::Mesh);
}

/// `fs` reads its push constants as a `DrawPush` after the mesh stage too.
#[test]
fn task_push_keeps_the_fields_fs_reads_where_draw_push_has_them() {
    let (draw, task) = (DrawPush::layout(), TaskPush::layout());
    let offset = |l: &concordia_shaders::Layout, name: &str| {
        l.fields.iter().find(|f| f.name == name).map(|f| f.offset)
    };
    for field in ["frame", "materials", "material"] {
        assert_eq!(offset(&task, field), offset(&draw, field), "{field}");
    }
    let push = TaskPush {
        frame: 1,
        instances: 2,
        items: 3,
        materials: 4,
        material: 5,
        meshes: 6,
        first: 7,
        count: 8,
        item_count: 9,
        views: 10,
        codes: 11,
        cull: 12,
        cascade: 13,
        pass: 14,
        visibility: 15,
    };
    let words: Vec<u8> = (1u32..=15).flat_map(|w| w.to_le_bytes()).collect();
    assert_eq!(push.bytes(), words);
    assert_eq!(push.bytes().len(), TaskPush::layout().size);
    assert!(push.bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
}

/// `fs` reads its push constants as a `DrawPush` whichever vertex shader ran.
#[test]
fn meshlet_push_keeps_the_fields_fs_reads_where_draw_push_has_them() {
    let (draw, meshlet) = (DrawPush::layout(), MeshletPush::layout());
    let offset = |l: &concordia_shaders::Layout, name: &str| {
        l.fields.iter().find(|f| f.name == name).map(|f| f.offset)
    };
    for field in ["frame", "materials", "material"] {
        assert_eq!(offset(&meshlet, field), offset(&draw, field), "{field}");
        assert!(offset(&draw, field).is_some(), "{field}");
    }
    assert!(MeshletPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
}

#[test]
fn meshlet_push_bytes_follow_the_layout() {
    let push = MeshletPush {
        frame: 1,
        instances: 2,
        entries: 3,
        materials: 4,
        material: 5,
        meshes: 6,
        first: 7,
        cascade: 8,
        pass: 9,
    };
    let words: Vec<u32> = (1..=8).collect();
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let nine: Vec<u8> = (1u32..=9).flat_map(|w| w.to_le_bytes()).collect();
    assert_eq!(push.bytes(), nine);
    assert_eq!(push.bytes().len(), MeshletPush::layout().size);
    let cull = CullPush {
        items: 1,
        item_count: 2,
        buckets: 3,
        views: 4,
        instances: 5,
        meshes: 6,
        codes: 7,
        drawn: 8,
        total: 9,
        pass: 10,
        visibility: 11,
    };
    let eleven: Vec<u8> = (1u32..=11).flat_map(|w| w.to_le_bytes()).collect();
    assert_eq!(cull.bytes(), eleven);
    assert_eq!(cull.bytes().len(), CullPush::layout().size);
    let compact = CompactPush {
        items: 1,
        item_count: 2,
        buckets: 3,
        drawn: 4,
        sums: 5,
        entries: 6,
        args: 7,
        total: 8,
    };
    assert_eq!(compact.bytes(), bytes);
    assert_eq!(compact.bytes().len(), CompactPush::layout().size);
}

/// Sparx's pushes (M11 11.6): every per-step pass and `sparx_init` (the generated kernels use
/// the same `SparxSimPush`, from `sparx_sim.slang`).
#[test]
fn sparx_pushes_match_the_passes() {
    use concordia_render::sparx::{SparxInitPush, SparxSimPush};
    for entry in [
        "sparx_setup",
        "sparx_args",
        "sparx_compact",
        "sparx_finalize",
    ] {
        check_push_in::<SparxSimPush>("sparx_passes.slang", entry, Stage::Compute);
    }
    check_push_in::<SparxInitPush>("sparx_passes.slang", "sparx_init", Stage::Compute);
    assert!(SparxSimPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
    assert!(SparxInitPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
}

/// Sparx's draw and sort pushes (M11 11.8) against `sparx_draw.slang` and `sparx_sort.slang`.
#[test]
fn sparx_draw_and_sort_pushes_match_their_shaders() {
    use concordia_render::sparx::draw::SparxDrawPush;
    use concordia_render::sparx::sort::SparxSortPush;
    check_push_in::<SparxDrawPush>("sparx_draw.slang", "sparx_sprite_vs", Stage::Vertex);
    check_push_in::<SparxDrawPush>("sparx_draw.slang", "sparx_sprite_fs", Stage::Fragment);
    check_push_in::<SparxDrawPush>("sparx_draw.slang", "sparx_mesh_vs", Stage::Vertex);
    check_push_in::<concordia_render::sparx::sort::SparxMeshArgsPush>(
        "sparx_sort.slang",
        "sparx_mesh_args",
        Stage::Compute,
    );
    for entry in ["sparx_sort_keys", "sparx_sort_step"] {
        check_push_in::<SparxSortPush>("sparx_sort.slang", entry, Stage::Compute);
    }
    assert!(SparxDrawPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
    assert!(SparxSortPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
    // Ribbons (11.9): the vertex stage shares the sprites' push; the passes have their own.
    use concordia_render::sparx::ribbon::SparxRibbonPush;
    check_push_in::<SparxDrawPush>("sparx_draw.slang", "sparx_ribbon_vs", Stage::Vertex);
    for entry in ["sparx_ribbon_keys", "sparx_ribbon_strip"] {
        check_push_in::<SparxRibbonPush>("sparx_ribbon.slang", entry, Stage::Compute);
    }
    assert!(SparxRibbonPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
}

/// Particle shadows' push (M10 10.3b) against every stage of `sparx_draw.slang` that takes it.
#[test]
fn sparx_shadow_push_matches_its_shaders() {
    use concordia_render::sparx::shadow::SparxShadowPush;
    for (entry, stage) in [
        ("sparx_shadow_vs", Stage::Vertex),
        ("sparx_page_vs", Stage::Vertex),
        ("sparx_shadow_cover_fs", Stage::Fragment),
        ("sparx_shadow_optical_fs", Stage::Fragment),
        ("sparx_page_fs", Stage::Fragment),
    ] {
        check_push_in::<SparxShadowPush>("sparx_draw.slang", entry, stage);
    }
    assert!(SparxShadowPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
}

/// Depth of field's push (M16 16.4): one struct for every `dof.slang` kernel.
#[test]
fn dof_push_matches_dof_slang() {
    for entry in [
        "dof_prepare",
        "dof_tiles",
        "dof_dilate",
        "dof_gather",
        "dof_composite",
    ] {
        check_push_in::<DofPush>("dof.slang", entry, Stage::Compute);
    }
    assert!(DofPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
}

/// Bloom's chain and composite pushes (M16 16.1).
#[test]
fn bloom_pushes_match_bloom_slang() {
    check_push_in::<BloomPush>("bloom.slang", "bloom_down", Stage::Compute);
    check_push_in::<BloomPush>("bloom.slang", "bloom_up", Stage::Compute);
    check_push_in::<BloomCompositePush>("bloom.slang", "bloom_composite_check", Stage::Compute);
}

/// The tonemap family's push (M16 16.3b): bloom's composite inputs plus the grade buffer.
#[test]
fn tonemap_post_push_matches_tonemap_slang() {
    check_push_in::<TonemapPostPush>("tonemap.slang", "tonemap_post", Stage::Fragment);
    assert!(TonemapPostPush::default().bytes().len() <= concordia_rhi::MAX_PUSH_CONSTANTS);
}

/// Motion blur's push, shared by its three kernels (M16 16.5).
#[test]
fn motion_blur_push_matches_motion_blur_slang() {
    for entry in [
        "motion_blur_tiles",
        "motion_blur_neighbours",
        "motion_blur_gather",
    ] {
        check_push_in::<MotionBlurPush>("motion_blur.slang", entry, Stage::Compute);
    }
}

/// Auto-exposure's metering push (M16 16.2).
#[test]
fn exposure_push_matches_exposure_slang() {
    check_push_in::<ExposurePush>("exposure.slang", "exposure_histogram", Stage::Compute);
    check_push_in::<ExposurePush>("exposure.slang", "exposure_clear", Stage::Compute);
}
