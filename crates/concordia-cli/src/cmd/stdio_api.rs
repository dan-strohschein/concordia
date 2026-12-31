//! `concordia run --serve-stdio` (M22 22.3d): the Engine API on this process's stdin and stdout,
//! for the program that started it. The run ends when stdin closes, so it never outlives its
//! starter.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use concordia_api::EngineHandle;
use concordia_api::transport::stdio;
use concordia_runtime::{OnStart, PlayError};
use tokio::sync::oneshot;

/// How often a run without a window looks at whether stdin closed.
const CLOSED_POLL: Duration = Duration::from_millis(50);

/// The API a run serves, and whether its caller has gone.
#[derive(Debug, Clone, Default)]
pub(crate) struct StdioApi {
    closed: Arc<AtomicBool>,
}

impl StdioApi {
    /// True once stdin has closed.
    pub(crate) fn closed(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.closed)
    }

    /// Resolves once `api`'s stdin closes; never without one.
    pub(crate) async fn closed_of(api: Option<&Self>) {
        let Some(api) = api else {
            return std::future::pending().await;
        };
        while !api.closed.load(Ordering::Acquire) {
            tokio::time::sleep(CLOSED_POLL).await;
        }
    }

    /// Starts serving the engine; what it returns stops serving when dropped.
    pub(crate) fn on_start(&self) -> OnStart {
        let closed = self.closed();
        Box::new(move |handle| Ok(Box::new(Serving::start(handle.clone(), closed)?)))
    }
}

/// The thread that serves; it ends, letting go of the engine, when dropped.
struct Serving {
    quit: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Serving {
    fn start(handle: EngineHandle, closed: Arc<AtomicBool>) -> Result<Self, PlayError> {
        let failed = |e: std::io::Error| PlayError::Failed(format!("serving stdin: {e}"));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(failed)?;
        let (quit, quitting) = oneshot::channel();
        let serve = move || {
            runtime.block_on(async {
                tokio::select! {
                    served = stdio::serve(&handle, tokio::io::stdin(), tokio::io::stdout()) => {
                        if let Err(e) = served {
                            eprintln!("concordia run: serving stdin: {e}");
                        }
                    }
                    _ = quitting => {}
                }
            });
            drop(handle);
            closed.store(true, Ordering::Release);
            // A read of stdin can't be cancelled; it ends with the process.
            runtime.shutdown_background();
        };
        let thread = std::thread::Builder::new()
            .name("stdio-api".into())
            .spawn(serve)
            .map_err(failed)?;
        Ok(Self {
            quit: Some(quit),
            thread: Some(thread),
        })
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        // Either end may be gone already.
        let _ = self.quit.take().map(|quit| quit.send(()));
        let _ = self.thread.take().map(std::thread::JoinHandle::join);
    }
}
