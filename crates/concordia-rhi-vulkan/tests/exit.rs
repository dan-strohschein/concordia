//! A process may end while a device still has work in flight: kept in a `static`, or dropped on
//! another thread as `main` returns (M8 8.12a). Each case runs this binary again as a child and
//! asserts that it exits cleanly. Real drivers crash there without the exit hook; lavapipe may not.

use std::num::NonZeroU32;
use std::process::Command as Process;
use std::sync::OnceLock;

use concordia_rhi::{
    ClearValue, ColorAttachment, Command, CommandList, Device, Format, LoadOp, QueueKind,
    RenderPassDesc, RhiError, SampleCount, StoreOp, Submit, TextureDesc, TextureUsage,
};
use concordia_rhi_vulkan::{Options, Validation, VulkanDevice};
use concordia_testkit::vulkan_required;

/// The child's mode (`static`, `thread` or `second`); unset in the parent.
const CHILD: &str = "CONCORDIA_EXIT_CHILD";

fn open() -> Option<VulkanDevice> {
    let options = Options {
        validation: Validation::IfAvailable,
        ..Options::default()
    };
    match VulkanDevice::new(&options) {
        Ok(device) => Some(device),
        Err(RhiError::NoDevice { reason }) => {
            assert!(
                !vulkan_required(),
                "CONCORDIA_REQUIRE_VULKAN=1 but no device: {reason}"
            );
            None
        }
        Err(other) => panic!("unexpected device error: {other}"),
    }
}

/// Submits a few hundred milliseconds of clears without waiting for them.
fn busy(device: &dyn Device) {
    let side = NonZeroU32::new(4096).unwrap();
    let texture = device
        .create_texture(&TextureDesc {
            width: side,
            height: side,
            mip_levels: NonZeroU32::MIN,
            samples: SampleCount::X1,
            format: Format::Rgba8Unorm,
            usage: TextureUsage::RENDER_TARGET,
            label: "busy".into(),
            ..Default::default()
        })
        .expect("a target");
    let mut list = CommandList::new("busy");
    for i in 0..2000 {
        let shade = (i % 2) as f32;
        list.push(Command::BeginRenderPass(RenderPassDesc {
            colors: vec![ColorAttachment {
                texture,
                resolve: None,
                load: LoadOp::Clear(ClearValue::Color([shade, 0.0, 0.0, 1.0])),
                store: StoreOp::Store,
            }],
            depth: None,
            extent: None,
        }))
        .push(Command::EndRenderPass);
    }
    device
        .submit(Submit {
            queue: QueueKind::Graphics,
            commands: &list,
            wait: &[],
            signal: &[],
        })
        .expect("submit");
}

/// The child's body: leaves a busy device behind as the process ends.
#[test]
#[ignore = "the exit tests run it in a child process"]
fn exit_child() {
    let Ok(mode) = std::env::var(CHILD) else {
        return;
    };
    if mode == "second" {
        // Closing the only device unloads the driver and the layers; the next one loads them again.
        drop(open().expect("the parent found a device"));
    }
    let device = open().expect("the parent found a device");
    busy(&device);
    match mode.as_str() {
        "static" | "second" => {
            static KEPT: OnceLock<VulkanDevice> = OnceLock::new();
            assert!(KEPT.set(device).is_ok());
        }
        "thread" => {
            let (busy_now, started) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                busy(&device);
                busy_now.send(()).unwrap();
                drop(device);
            });
            started.recv().unwrap();
        }
        other => panic!("unknown {CHILD} mode {other:?}"),
    }
}

/// Runs `exit_child` in `mode` and asserts it exits cleanly.
fn child_exits_cleanly(mode: &str) {
    if open().is_none() {
        return;
    }
    let out = Process::new(std::env::current_exe().unwrap())
        .args(["exit_child", "--exact", "--ignored", "--nocapture"])
        .env(CHILD, mode)
        .output()
        .expect("the child runs");
    assert!(
        out.status.success(),
        "the {mode} child ended with {}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("1 passed"),
        "the child ran its body:\n{stdout}"
    );
}

#[test]
fn a_device_left_in_a_static_with_work_in_flight_exits_cleanly() {
    child_exits_cleanly("static");
}

#[test]
fn a_device_dropped_on_another_thread_during_exit_exits_cleanly() {
    child_exits_cleanly("thread");
}

#[test]
fn a_second_device_after_the_first_closed_exits_cleanly() {
    child_exits_cleanly("second");
}
