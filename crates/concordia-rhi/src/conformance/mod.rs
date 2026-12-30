//! The backend-agnostic conformance suite. Each backend instantiates it with
//! [`conformance_tests!`](crate::conformance_tests) in its `tests/conformance.rs`.

mod accel;
mod attachmentless;
mod cases;
mod depth;
mod indirect;
mod mesh;
mod regions;
mod surface;
mod targets;
mod temporal;
mod util;
mod volume;

pub use accel::*;
pub use attachmentless::*;
pub use cases::*;
pub use depth::*;
pub use indirect::*;
pub use mesh::*;
pub use regions::*;
pub use surface::*;
pub use targets::*;
pub use temporal::*;
pub use volume::*;

use std::path::PathBuf;

use crate::pipeline::ShaderSource;

/// Directory of the conformance shaders (`*.slang`; `import bindless;` from `concordia-shaders`).
pub fn shader_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/conformance"))
}

/// A pipeline stage, for shader lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderStage {
    /// Compute kernel.
    Compute,
    /// Vertex shader.
    Vertex,
    /// Fragment shader.
    Fragment,
    /// Mesh shader.
    Mesh,
    /// Object (task/amplification) shader.
    Object,
}

/// Compiles conformance shaders for the device under test (backends compile `shader_dir()/<name>.slang`).
pub trait ShaderProvider {
    /// The `entry` of conformance shader `name`, and its thread group size (compute, mesh, object).
    fn shader(
        &self,
        name: &str,
        entry: &str,
        stage: ShaderStage,
    ) -> (ShaderSource, Option<[u32; 3]>);
}

/// What each case gets besides the device.
pub struct Harness<'a> {
    /// Golden comparisons.
    pub golden: &'a dyn GoldenCheck,
    /// Shader compilation.
    pub shaders: &'a dyn ShaderProvider,
}

/// Compares a rendered RGBA8 image with a golden (backends pass a `concordia-testkit` implementation).
pub trait GoldenCheck {
    /// Panics if `rgba` (tightly packed `width`×`height`) does not match golden `name` within its
    /// tolerance (`tests/golden/rhi/tolerances.ron`).
    fn check(&self, name: &str, width: u32, height: u32, rgba: &[u8]);
}

/// One `#[test]` per conformance case. `$make` returns `Option<Box<dyn Device>>` (`None` skips);
/// `$golden` is a `GoldenCheck` and `$shaders` a `ShaderProvider`. An optional
/// `finish = |device: &dyn Device| ...` runs after each case (e.g. to fail on validation errors).
#[macro_export]
macro_rules! conformance_tests {
    ($make:expr, $golden:expr, $shaders:expr) => {
        $crate::conformance_tests!($make, $golden, $shaders, finish = |_: &dyn $crate::Device| {});
    };
    ($make:expr, $golden:expr, $shaders:expr, finish = $finish:expr) => {
        $crate::conformance_tests!(@cases $make, $golden, $shaders, $finish;
            device_reports_caps_and_limits,
            buffer_upload_and_readback_round_trips,
            compute_dispatch_writes_expected_values,
            compute_pipeline_stays_bound_across_a_barrier,
            compute_reads_bindless_buffer_by_index,
            triangle_renders_golden,
            clear_color_readback_is_exact,
            depth_test_orders_overlapping_triangles,
            msaa4x_resolve_produces_antialiased_edge,
            barrier_between_compute_write_and_fragment_read_is_respected,
            destroyed_buffer_keeps_its_slot_for_in_flight_work,
            transient_textures_aliased_in_same_heap_do_not_corrupt,
            timeline_fence_signals_monotonically,
            readback_of_frame_n_does_not_block_frame_n_plus_1_submission,
            pipeline_creation_error_is_reported_not_panicked,
            invalid_descriptors_and_stale_handles_are_errors,
            destroyed_pipeline_outlives_in_flight_work,
            ray_queries_hit_a_built_scene,
            rebuilt_scenes_keep_overlapping_frames_apart,
            acceleration_structure_misuse_is_reported,
            static_samplers_filter_and_address_as_named,
            additive_blend_sums_overlapping_draws,
            multiply_blend_scales_the_target_and_keeps_its_alpha,
            subtract_blend_takes_the_source_from_the_target_and_keeps_its_alpha,
            submit_timed_reports_the_gpu_time_once,
            timer_scopes_report_each_scope_once_in_order,
            empty_timer_scope_is_reported,
            clip_space_y_is_up_and_back_faces_cull,
            unwritten_and_freed_texture_slots_read_zero,
            draw_indirect_reads_its_arguments_from_a_buffer,
            draw_indexed_indirect_reads_its_arguments_from_a_buffer,
            compute_written_arguments_drive_an_indirect_draw,
            indirect_draws_see_vertex_and_instance_ids_from_zero,
            indirect_arguments_out_of_range_are_errors,
            viewport_maps_clip_space_into_its_rectangle,
            scissor_discards_outside_its_rectangle,
            each_pass_starts_with_the_full_viewport,
            viewport_and_scissor_outside_the_target_are_errors,
            copy_texture_copies_a_region_between_mips_and_textures,
            copy_texture_rejects_mismatched_formats_and_out_of_range_regions,
            copy_buffer_to_texture_writes_only_its_region,
            copy_buffer_to_texture_region_misuse_is_reported,
            mesh_stage_draws_without_an_object_stage,
            object_payload_reaches_every_mesh_group,
            mesh_output_counts_below_the_declared_maximum_draw_only_those,
            mesh_and_vertex_draws_share_one_depth_buffer,
            mesh_pipeline_misuse_is_reported,
            rg16_float_renders_and_reads_back,
            write_mask_leaves_a_target_untouched,
            depth_resolve_min_keeps_the_farthest_sample,
            depth_resolve_sample_zero_works_everywhere,
            temporal_scaler_upscales_a_frame,
            attachmentless_pass_writes_storage_from_fragments,
            texture_3d_round_trips_through_upload_and_readback,
            texture_3d_samples_trilinearly,
            texture_3d_storage_writes_are_visible_to_a_later_dispatch,
            texture_3d_box_copy_moves_only_its_region
        );
    };
    (@cases $make:expr, $golden:expr, $shaders:expr, $finish:expr; $($name:ident),+) => {$(
        #[test]
        fn $name() {
            let Some(device) = ($make)() else { return };
            let harness = $crate::conformance::Harness { golden: &$golden, shaders: &$shaders };
            $crate::conformance::$name(&*device, &harness);
            ($finish)(&*device);
        }
    )+};
}

/// One `#[test]` per surface conformance case. `$make` returns `Option<Box<dyn Device>>` (`None`
/// skips) and `$surface` a [`TestSurface`]; `finish` runs after each case as above.
#[macro_export]
macro_rules! surface_conformance_tests {
    ($make:expr, $surface:expr) => {
        $crate::surface_conformance_tests!($make, $surface, finish = |_: &dyn $crate::Device| {});
    };
    ($make:expr, $surface:expr, finish = $finish:expr) => {
        $crate::surface_conformance_tests!(@cases $make, $surface, $finish;
            acquire_clear_present_cycles_without_leaking_handles,
            surface_misuse_is_reported,
            present_signals_timelines_and_reports_presentation,
            present_reports_the_gpu_time_of_its_commands,
            acquire_follows_the_requested_size,
            destroying_a_surface_releases_its_acquired_image,
            reports_arrive_without_another_device_call
        );
    };
    (@cases $make:expr, $surface:expr, $finish:expr; $($name:ident),+) => {$(
        #[test]
        fn $name() {
            let Some(device) = ($make)() else { return };
            $crate::conformance::$name(&*device, &$surface);
            ($finish)(&*device);
        }
    )+};
}
