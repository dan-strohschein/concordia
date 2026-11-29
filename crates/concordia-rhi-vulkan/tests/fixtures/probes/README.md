# Vulkan probe fixtures

`ProbeRecord`s (`concordia_rhi_vulkan::probe_record()`) that `tests/caps_table.rs` turns into caps on every OS.

- `lavapipe.probe.json`: **recorded** on GitHub's `ubuntu-24.04` runner (Mesa lavapipe, LLVM 20.1.2, Vulkan 1.4.318) by the `vulkan (lavapipe)` CI job, 2026-11-24, and re-recorded on 2026-11-25 (run 45542818899, Mesa 25.2.8) after 4.1v(b), so it has the swapchain and instance surface extensions and the non-uniform-indexing features (which had been added by hand). Its `mesh` section (`VK_EXT_mesh_shader`'s features and limits) was recorded on 2026-11-25 by run 45677415617 (4.3b). Re-record with `cargo nextest run -p concordia-rhi-vulkan --run-ignored only -E 'test(print_this_machines_probe_record)' --no-capture` (the on-demand `vulkan` workflow prints it every run), and add real-GPU records (the author's Linux machine, MoltenVK) when they are tested.

- **M9 9.0b1:** `lavapipe.probe.json` re-recorded on 2026-11-29 by run 46226928207 (Mesa lavapipe, LLVM 20.1.2): the ray-query extensions and `ray` section, `depth_resolve_modes` (sample zero only) and `max_framebuffer_extent`, M4's open item. The 3090 record gained the extensions and its `ray` section by hand (the `vulkan-gpu` workflow doesn't print the record; the 3090 passed every ray-query test in run 46224856433).
- **M9 9.0b3:** `max_image_dimension_3d` was added to both records by hand (lavapipe 2048, the 3090 16384) until the workflows re-record them.

- `nvidia-rtx3090.probe.json`: **recorded** on a real GPU, an NVIDIA GeForce RTX 3090 (driver 580.178.04, Vulkan 1.4.312, Linux), 2026-11-28 (M8 8.12c), with the same command. The first real-GPU record: a discrete device with mesh and task shaders and its own memory.

Variations (missing features, no timestamps, few bindless slots, an old API) are built in the test from this record.
