//! The Tokio runtime that carries the network connections.
//!
//! GTK owns the main thread. Connections run on this runtime's threads, and
//! their results come back to the main thread through futures and channels
//! that `glib::spawn_future_local` can await.

use std::future::Future;
use std::sync::LazyLock;

use tokio::runtime::{Builder, Runtime};
use tokio::task::JoinHandle;

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("rex-net")
        .enable_all()
        .build()
        .expect("starting the network runtime")
});

/// Runs a future on the network runtime.
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    RUNTIME.spawn(future)
}

/// Runs `f` with the network runtime entered, for calls that spawn tasks.
pub fn enter<T>(f: impl FnOnce() -> T) -> T {
    let _guard = RUNTIME.enter();
    f()
}
