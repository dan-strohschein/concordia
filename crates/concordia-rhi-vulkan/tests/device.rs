//! Vulkan-only device behaviour (M4 4.1v(a)). Device cases skip without Vulkan unless
//! CONCORDIA_REQUIRE_VULKAN=1; they run under validation and fail on any validation error.

use std::num::NonZeroU64;

use concordia_rhi::{
    BufferDesc, BufferUsage, CapsMask, Command, CommandList, ComputePipelineDesc, Device,
    MemoryLocation, MeshPipelineDesc, QueueKind, RhiError, ShaderSource, Submit, TimerScope,
};
use concordia_rhi_vulkan::{Options, Validation, ValidationLog, VulkanDevice, new_headless};
use concordia_testkit::vulkan_required;

fn open(mask: CapsMask) -> Option<(VulkanDevice, ValidationLog)> {
    let required = vulkan_required();
    let log = ValidationLog::new();
    let options = Options {
        validation: if required {
            Validation::Required
        } else {
            Validation::IfAvailable
        },
        mask,
        log: Some(log.clone()),
        strict: false,
    };
    match VulkanDevice::new(&options) {
        Ok(device) => Some((device, log)),
        Err(RhiError::NoDevice { reason }) => {
            assert!(
                !required,
                "CONCORDIA_REQUIRE_VULKAN=1 but no device: {reason}"
            );
            None
        }
        Err(other) => panic!("unexpected device error: {other}"),
    }
}

fn assert_clean(log: &ValidationLog) {
    let errors = log.take();
    assert!(
        errors.is_empty(),
        "validation errors:\n{}",
        errors.join("\n")
    );
}

fn buffer(
    device: &dyn Device,
    size: u64,
    usage: BufferUsage,
    memory: MemoryLocation,
) -> concordia_rhi::Buffer {
    let desc = BufferDesc {
        size: NonZeroU64::new(size).unwrap(),
        usage,
        memory,
        label: "test".into(),
    };
    device.create_buffer(&desc).unwrap()
}

fn run(device: &dyn Device, list: &CommandList) -> Result<(), RhiError> {
    device.submit(Submit {
        queue: QueueKind::Graphics,
        commands: list,
        wait: &[],
        signal: &[],
    })
}

/// Runs everywhere: on a machine without a Vulkan loader (the author's Mac) this is the skip path.
#[test]
fn without_a_loader_or_device_the_backend_is_no_device() {
    match new_headless() {
        Ok(device) => assert_eq!(device.caps().backend, concordia_rhi::Backend::Vulkan),
        Err(RhiError::NoDevice { reason }) => {
            assert!(
                !vulkan_required(),
                "CONCORDIA_REQUIRE_VULKAN=1 but no device: {reason}"
            );
            assert!(!reason.is_empty());
        }
        Err(other) => panic!("a missing Vulkan must be NoDevice, got {other}"),
    }
}

#[test]
fn the_validation_layer_is_on_when_required() {
    let Some((device, _)) = open(CapsMask::default()) else {
        return;
    };
    if vulkan_required() {
        assert!(device.validation_enabled());
    }
}

#[test]
fn validation_errors_reach_the_log() {
    let Some((device, log)) = open(CapsMask::default()) else {
        return;
    };
    if !device.validation_enabled() {
        return;
    }
    device.report_validation_error_for_tests("deliberate test error");
    let errors = log.take();
    assert!(
        errors.iter().any(|e| e.contains("deliberate test error")),
        "{errors:?}"
    );
}

/// Strict mode (`CONCORDIA_VULKAN_VALIDATION=strict`): once the layer reports an error, the next
/// submit, wait or read fails with it, so tests that never see the device still fail.
#[test]
fn strict_validation_fails_the_next_call() {
    let Some((_, _)) = open(CapsMask::default()) else {
        return;
    };
    let log = ValidationLog::new();
    let options = Options {
        validation: Validation::IfAvailable,
        log: Some(log.clone()),
        strict: true,
        ..Options::default()
    };
    let device = VulkanDevice::new(&options).expect("a device (one opened above)");
    if !device.validation_enabled() {
        assert!(!vulkan_required(), "CI has the layer");
        return;
    }
    let empty = CommandList::new("empty");
    run(&device, &empty).expect("clean before any error");
    device.report_validation_error_for_tests("deliberate strict error");
    let err = run(&device, &empty).expect_err("strict mode fails the next call");
    assert!(matches!(err, RhiError::Invalid { .. }), "{err}");
    assert!(err.to_string().contains("deliberate strict error"), "{err}");
    assert!(device.wait_idle().is_err(), "and every call after it");
    log.take();
}

#[test]
fn destroyed_resources_outlive_their_last_submission() {
    let Some((device, log)) = open(CapsMask::default()) else {
        return;
    };
    let src = buffer(&device, 256, BufferUsage::COPY_SRC, MemoryLocation::Upload);
    let dst = buffer(
        &device,
        256,
        BufferUsage::COPY_DST,
        MemoryLocation::Readback,
    );
    device.write_buffer(src, 0, &[7; 256]).unwrap();
    let mut list = CommandList::new("copy then destroy");
    list.push(Command::CopyBuffer {
        src,
        src_offset: 0,
        dst,
        dst_offset: 0,
        size: 256,
    });
    run(&device, &list).unwrap();
    device.destroy_buffer(src);
    assert!(matches!(
        device.read_buffer(src, 0, 4),
        Err(RhiError::StaleHandle { .. })
    ));
    device.wait_idle().unwrap();
    assert_eq!(device.read_buffer(dst, 0, 256).unwrap(), vec![7; 256]);
    assert_clean(&log);
}

/// While one thread fills a buffer, others go on using the device; whoever reads the buffer waits
/// for the filler, and destroying it frees nothing under its hands.
#[test]
fn a_buffer_is_filled_beside_other_work() {
    let Some((device, log)) = open(CapsMask::default()) else {
        return;
    };
    let usage = BufferUsage::COPY_SRC;
    let [a, b, doomed] = [0; 3].map(|_| buffer(&device, 256, usage, MemoryLocation::Upload));
    let (filling, go_on) = (std::sync::Barrier::new(2), std::sync::Barrier::new(2));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut fill = |to: &mut [u8]| {
                filling.wait();
                go_on.wait();
                to.fill(7);
            };
            device.fill_buffer(a, 0, 256, &mut fill).unwrap();
        });
        filling.wait();
        // With the device's lock held over the fill, this would wait forever.
        device.write_buffer(b, 0, &[3; 256]).unwrap();
        let read = scope.spawn(|| device.read_buffer(a, 0, 256).unwrap());
        go_on.wait();
        assert_eq!(read.join().unwrap(), vec![7; 256], "the whole fill");
    });
    assert_eq!(device.read_buffer(b, 0, 256).unwrap(), vec![3; 256]);
    let mut fill = |to: &mut [u8]| {
        device.destroy_buffer(doomed);
        device.wait_idle().unwrap();
        to.fill(9);
        assert!(to.iter().all(|b| *b == 9));
    };
    device.fill_buffer(doomed, 0, 256, &mut fill).unwrap();
    device.wait_idle().unwrap();
    assert!(device.read_buffer(doomed, 0, 4).is_err(), "destroyed");
    assert_clean(&log);
}

#[test]
fn masked_timestamps_report_no_scopes() {
    let mask = CapsMask {
        timestamps: true,
        ..CapsMask::default()
    };
    let Some((device, log)) = open(mask) else {
        return;
    };
    assert!(!device.caps().timestamp_granularity.times_passes());
    let a = buffer(&device, 64, BufferUsage::COPY_SRC, MemoryLocation::Upload);
    let b = buffer(&device, 64, BufferUsage::COPY_DST, MemoryLocation::Readback);
    let mut list = CommandList::new("masked");
    list.push(Command::BeginTimer(TimerScope(1)))
        .push(Command::CopyBuffer {
            src: a,
            src_offset: 0,
            dst: b,
            dst_offset: 0,
            size: 64,
        })
        .push(Command::EndTimer);
    let (tx, rx) = std::sync::mpsc::channel();
    device
        .submit_timed(
            Submit {
                queue: QueueKind::Graphics,
                commands: &list,
                wait: &[],
                signal: &[],
            },
            Box::new(move |t| tx.send(t).unwrap()),
        )
        .unwrap();
    device.wait_idle().unwrap();
    let timing = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert!(timing.scopes.is_empty(), "{timing:?}");
    assert_clean(&log);
}

#[test]
fn timeline_signals_must_grow() {
    let Some((device, log)) = open(CapsMask::default()) else {
        return;
    };
    let timeline = device.create_timeline(0).unwrap();
    let empty = CommandList::new("tick");
    let submit = |value| {
        device.submit(Submit {
            queue: QueueKind::Graphics,
            commands: &empty,
            wait: &[],
            signal: &[(timeline, value)],
        })
    };
    submit(5).unwrap();
    assert!(matches!(submit(3), Err(RhiError::Invalid { .. })));
    assert!(
        device
            .wait_timeline(timeline, 5, std::time::Duration::from_secs(5))
            .unwrap()
    );
    assert_clean(&log);
}

#[test]
fn wrong_shader_language_and_mesh_pipelines_are_errors() {
    let Some((device, log)) = open(CapsMask::default()) else {
        return;
    };
    let msl = ShaderSource::Msl {
        source: "kernel void k() {}".into(),
        entry: "k".into(),
    };
    let desc = ComputePipelineDesc {
        shader: msl.clone(),
        threads_per_group: [1, 1, 1],
        label: "msl".into(),
    };
    assert!(matches!(
        device.create_compute_pipeline(&desc),
        Err(RhiError::Invalid { .. })
    ));
    let mesh = MeshPipelineDesc {
        object: None,
        mesh: concordia_rhi::MeshStage {
            shader: msl.clone(),
            threads_per_group: [1, 1, 1],
            max_vertices: 3,
            max_primitives: 1,
        },
        fragment: Some(msl),
        color_formats: vec![concordia_rhi::Format::Rgba8Unorm],
        depth: None,
        samples: concordia_rhi::SampleCount::X1,
        cull: concordia_rhi::CullMode::None,
        blend: concordia_rhi::BlendMode::Opaque,
        color_writes: concordia_rhi::ColorWrites::ALL,
        label: "mesh".into(),
    };
    // With mesh shaders (lavapipe) MSL is refused like any other stage; without, the pipeline is.
    let made = device.create_mesh_pipeline(&mesh);
    match device.caps().mesh_shaders {
        true => assert!(matches!(made, Err(RhiError::Invalid { .. })), "{made:?}"),
        false => assert!(matches!(made, Err(RhiError::Unsupported(_))), "{made:?}"),
    }
    assert_clean(&log);
}

#[test]
fn out_of_range_copies_and_cpu_access_are_errors() {
    let Some((device, log)) = open(CapsMask::default()) else {
        return;
    };
    let a = buffer(&device, 64, BufferUsage::COPY_SRC, MemoryLocation::Upload);
    let gpu = buffer(&device, 64, BufferUsage::COPY_DST, MemoryLocation::GpuOnly);
    let mut list = CommandList::new("overflow");
    list.push(Command::CopyBuffer {
        src: a,
        src_offset: 32,
        dst: gpu,
        dst_offset: 0,
        size: 64,
    });
    assert!(matches!(run(&device, &list), Err(RhiError::Invalid { .. })));
    assert!(matches!(
        device.write_buffer(a, 60, &[0; 8]),
        Err(RhiError::Invalid { .. })
    ));
    assert!(matches!(
        device.read_buffer(gpu, 0, 4),
        Err(RhiError::Invalid { .. })
    ));
    device.wait_idle().unwrap();
    assert_clean(&log);
}
