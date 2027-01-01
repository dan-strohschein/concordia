//! concordia-tests' integration tests and milestone gates in one binary, so the engine links
//! once (2026-11-27). Test names start with their file's module: `just gate-tests M<n>` selects
//! `test(/^m<n>_/)`. `bless_reference` stays its own (release-only) binary.

mod anim_oracle;
mod anim_oracle_machines;
mod canyon;
mod cloth;
mod cloth_golden;
mod cloth_paint;
mod coop;
mod destruction_golden;
mod godot_anim;
mod godot_import;
mod godot_instance_params;
mod godot_sample;
mod graph_library;
// The M5 gate's imports (5.14), one copy shared by its `m5_*` files and `m21_port_gaps`.
#[path = "../gates/support/import_gate.rs"]
mod import_gate;
mod lamplight_content;
mod lamplight_night;
mod lamplight_showcase;
mod lamplight_snuffer;
mod lamplight_town;
mod lamplight_ui;
mod lamplight_world;
#[path = "../gates/m0_headless_mcp.rs"]
mod m0_headless_mcp;
#[path = "../gates/m0_live_check.rs"]
mod m0_live_check;
#[path = "../gates/m10_caching.rs"]
mod m10_caching;
#[path = "../gates/m10_correctness.rs"]
mod m10_correctness;
#[path = "../gates/m10_fallbacks.rs"]
mod m10_fallbacks;
#[path = "../gates/m10_perf.rs"]
mod m10_perf;
#[path = "../gates/m10_quality.rs"]
mod m10_quality;
#[path = "../gates/m10_scenes.rs"]
mod m10_scenes;
#[path = "../gates/m10_smrt.rs"]
mod m10_smrt;
#[path = "../gates/m10_temporal.rs"]
mod m10_temporal;
#[path = "../gates/m11_live_vfx.rs"]
mod m11_live_vfx;
#[path = "../gates/m11_sparx.rs"]
mod m11_sparx;
#[path = "../gates/m11_sparx_perf.rs"]
mod m11_sparx_perf;
#[path = "../gates/m12_live_animator.rs"]
mod m12_live_animator;
#[path = "../gates/m12_rig.rs"]
mod m12_rig;
#[path = "../gates/m12_rig_perf.rs"]
mod m12_rig_perf;
#[path = "../gates/m13_godot_graphs.rs"]
mod m13_godot_graphs;
#[path = "../gates/m15_uvs.rs"]
mod m15_uvs;
#[path = "../gates/m16_post.rs"]
mod m16_post;
#[path = "../gates/m19_new_project.rs"]
mod m19_new_project;
#[path = "../gates/m1_live_check.rs"]
mod m1_live_check;
#[path = "../gates/m1_mcp_coverage.rs"]
mod m1_mcp_coverage;
#[path = "../gates/m1_mcp_screenshot.rs"]
mod m1_mcp_screenshot;
#[path = "../gates/m1_physics_golden.rs"]
mod m1_physics_golden;
#[path = "../gates/m20_sequence.rs"]
mod m20_sequence;
#[path = "../gates/m21_port_gaps.rs"]
mod m21_port_gaps;
#[path = "../gates/m22_networking.rs"]
mod m22_networking;
mod m23_arena;
#[path = "../gates/m23a_actors.rs"]
mod m23a_actors;
#[path = "../gates/m23c_arena.rs"]
mod m23c_arena;
#[path = "../gates/m2_lamplight.rs"]
mod m2_lamplight;
#[path = "../gates/m3_live_studio.rs"]
mod m3_live_studio;
#[path = "../gates/m3_replay_assert.rs"]
mod m3_replay_assert;
#[path = "../gates/m3_studio_loop_scripted.rs"]
mod m3_studio_loop_scripted;
#[path = "../gates/m3_studio_sync.rs"]
mod m3_studio_sync;
#[path = "../gates/m3s_enforcement.rs"]
mod m3s_enforcement;
#[path = "../gates/m3s_live_check.rs"]
mod m3s_live_check;
#[path = "../gates/m3s_shared_engine.rs"]
mod m3s_shared_engine;
#[path = "../gates/m3s_studio_sync.rs"]
mod m3s_studio_sync;
#[path = "../gates/m3s_task_board.rs"]
mod m3s_task_board;
#[path = "../gates/m3s_team_questions.rs"]
mod m3s_team_questions;
#[path = "../gates/m4_fallbacks.rs"]
mod m4_fallbacks;
#[path = "../gates/m4_graph_enemy.rs"]
mod m4_graph_enemy;
#[path = "../gates/m4_lighting_quality.rs"]
mod m4_lighting_quality;
#[path = "../gates/m4_meshlet_geometry.rs"]
mod m4_meshlet_geometry;
#[path = "../gates/m5_godot_anim.rs"]
mod m5_godot_anim;
#[path = "../gates/m5_godot_import.rs"]
mod m5_godot_import;
#[path = "../gates/m5_godot_playable.rs"]
mod m5_godot_playable;
#[path = "../gates/m5_licenses.rs"]
mod m5_licenses;
#[path = "../gates/m5_unreal_import.rs"]
mod m5_unreal_import;
#[path = "../gates/m5_uv.rs"]
mod m5_uv;
#[path = "../gates/m6_evolve.rs"]
mod m6_evolve;
#[path = "../gates/m6_live_plugin.rs"]
mod m6_live_plugin;
#[path = "../gates/m7_crowd.rs"]
mod m7_crowd;
#[path = "../gates/m7_crowd_perf.rs"]
mod m7_crowd_perf;
#[path = "../gates/m8_destruction.rs"]
mod m8_destruction;
#[path = "../gates/m8_garments.rs"]
mod m8_garments;
#[path = "../gates/m9_dynamics.rs"]
mod m9_dynamics;
#[path = "../gates/m9_fallbacks.rs"]
mod m9_fallbacks;
#[path = "../gates/m9_fog_hall.rs"]
mod m9_fog_hall;
#[path = "../gates/m9_perf.rs"]
mod m9_perf;
#[path = "../gates/m9_quality.rs"]
mod m9_quality;
#[path = "../gates/m_minus1_scaffold.rs"]
mod m_minus1_scaffold;
mod playtest;
mod port_gate;
#[path = "../gates/port_m19.rs"]
mod port_m19;
#[path = "../gates/port_m5.rs"]
mod port_m5;
mod quarry;
mod reference_blessing;
mod replay_m1_physics;
mod repo_hygiene;
mod rig_fixtures;
mod server;
mod snuffer_twin;
mod test_room;
mod unreal_bundle;
mod unreal_port;
mod vfx_effects;
mod volume_light;
