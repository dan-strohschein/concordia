//! Ending the process while devices live (M8 8.12a): a hook that runs before the driver's own exit
//! handlers makes every device idle, and no Vulkan call is made after it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError, RwLock, RwLockReadGuard, Weak};
use std::time::{Duration, Instant};

/// How long the exit hook waits for devices being destroyed on other threads.
const DROP_WAIT: Duration = Duration::from_secs(5);

/// A device the exit hook makes idle.
pub(crate) trait Quiesce: Send + Sync {
    /// Waits for the GPU under the device's lock (after [`gate`] is shut, no call follows).
    fn quiesce(&self);
}

/// The process-wide shutdown flag and the device drops in progress.
pub(crate) struct ExitGate {
    shut: AtomicBool,
    drops: RwLock<()>,
}

impl ExitGate {
    /// An open gate.
    pub(crate) const fn new() -> Self {
        Self {
            shut: AtomicBool::new(false),
            drops: RwLock::new(()),
        }
    }

    /// True once the process is ending: make no Vulkan call.
    pub(crate) fn is_shut(&self) -> bool {
        self.shut.load(Ordering::Acquire)
    }

    /// Holds off the end of the process while a device is destroyed; `None` once it is ending
    /// (leak the device instead).
    pub(crate) fn begin_drop(&self) -> Option<RwLockReadGuard<'_, ()>> {
        // Taken before the flag is read: `wait_for_drops` then sees every drop that got in.
        let guard = self.drops.read().unwrap_or_else(PoisonError::into_inner);
        (!self.is_shut()).then_some(guard)
    }

    /// Marks the process as ending.
    fn shut(&self) {
        self.shut.store(true, Ordering::Release);
    }

    /// Waits up to `bound` for the drops in progress; false if one outlasts it.
    fn wait_for_drops(&self, bound: Duration) -> bool {
        let deadline = Instant::now() + bound;
        loop {
            if self.drops.try_write().is_ok() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

static GATE: ExitGate = ExitGate::new();
static LIVE: Mutex<Vec<Weak<dyn Quiesce>>> = Mutex::new(Vec::new());

/// The process's gate.
pub(crate) fn gate() -> &'static ExitGate {
    &GATE
}

/// Tracks `device` for the exit hook. Call it after the instance exists, so the driver's own exit
/// handlers are registered first and run after ours. Every device installs the hook again: closing
/// the last one unloads the driver, and the next registers new handlers, later than an old hook.
pub(crate) fn register(device: Weak<dyn Quiesce>) {
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    live.retain(|d| d.strong_count() > 0);
    live.push(device);
    // SAFETY: `on_exit` is a plain `extern "C"` function that never unwinds, and may run more than
    // once. A failed registration leaves the old behaviour.
    let _ = unsafe { atexit(on_exit) };
}

unsafe extern "C" {
    /// The C library's `atexit`: runs `callback` when the process ends, before handlers
    /// registered earlier (the driver's).
    fn atexit(callback: extern "C" fn()) -> std::ffi::c_int;
}

/// Shuts the gate, makes every live device idle, then waits for drops on other threads. Running it
/// again does nothing more.
extern "C" fn on_exit() {
    GATE.shut();
    let live: Vec<_> = std::mem::take(&mut *LIVE.lock().unwrap_or_else(PoisonError::into_inner));
    for device in live.iter().filter_map(Weak::upgrade) {
        device.quiesce();
    }
    let _ = GATE.wait_for_drops(DROP_WAIT);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn a_shut_gate_refuses_new_drops() {
        let gate = ExitGate::new();
        assert!(!gate.is_shut());
        assert!(gate.begin_drop().is_some());
        gate.shut();
        assert!(gate.is_shut());
        assert!(gate.begin_drop().is_none());
    }

    #[test]
    fn waiting_ends_when_the_drops_in_progress_finish() {
        let gate = Arc::new(ExitGate::new());
        let (held, holding) = channel();
        let dropper = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                let _guard = gate.begin_drop().expect("open");
                held.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(50));
            })
        };
        holding.recv().unwrap();
        let start = Instant::now();
        gate.shut();
        assert!(gate.wait_for_drops(Duration::from_secs(5)));
        assert!(
            start.elapsed() >= Duration::from_millis(30),
            "it waited for the drop"
        );
        dropper.join().unwrap();
    }

    #[test]
    fn waiting_gives_up_after_its_bound() {
        let gate = Arc::new(ExitGate::new());
        let (held, holding) = channel();
        let (release, released) = channel::<()>();
        let dropper = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                let _guard = gate.begin_drop().expect("open");
                held.send(()).unwrap();
                let _ = released.recv();
            })
        };
        holding.recv().unwrap();
        gate.shut();
        assert!(!gate.wait_for_drops(Duration::from_millis(50)));
        release.send(()).unwrap();
        dropper.join().unwrap();
    }
}
