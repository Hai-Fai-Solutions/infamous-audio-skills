//! The writer thread: the files the app produces are written here, not in the tick.
//!
//! The app writes two files while it runs: the status snapshot the diagnostics server
//! reads (about once a second) and the autosave copy of the project (about every five
//! seconds). Both of them end in an `fsync`, and an `fsync` on a slow or network file
//! system takes hundreds of milliseconds — sometimes seconds. The tick of the window
//! runs thirty times a second, so a tick that waits for a write stops the window: the
//! meters and the playhead freeze and no input is processed (spec S12, review focus 9).
//!
//! So the tick only **arms** a write: it hands the write to this thread and goes on.
//! The thread carries the writes out, one after the other, and reports the ones that
//! failed.
//!
//! The thread belongs to the runtime: it is joined when the runtime goes away, and it
//! is woken properly when it is told to stop — a thread that waits for ever would keep
//! the app from exiting.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use infamous_adapter_mcp::{AppStatus, write_status};
use infamous_application::{PreparedWrite, StorageError, WriteFailure, WriteQueue};

/// What a write is called in the log and in the status line.
pub const STATUS_WRITE: &str = "status file";

/// What the writer thread and the queue share.
struct Shared {
    /// The writes that are waiting.
    queue: Mutex<VecDeque<Box<dyn PreparedWrite>>>,
    /// Woken when a write arrives or when the thread is told to stop.
    wake: Condvar,
    /// Set when the thread is told to stop.
    shutdown: AtomicBool,
    /// The writes that failed.
    failures: Mutex<Vec<WriteFailure>>,
}

/// A mutex that ignores poisoning: a write that panics must not take the writer down.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread that carries the writes out.
///
/// The queue it hands out is what the app writes through; the thread itself is joined
/// when the writer is dropped.
pub struct ThreadWriter {
    /// What the thread and the queue share.
    shared: Arc<Shared>,
    /// The thread, joined when the writer is dropped.
    handle: Option<JoinHandle<()>>,
}

impl ThreadWriter {
    /// Starts the writer thread.
    pub fn new() -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            shutdown: AtomicBool::new(false),
            failures: Mutex::new(Vec::new()),
        });
        let thread_shared = Arc::clone(&shared);
        let handle = match std::thread::Builder::new()
            .name("infamous-writer".to_owned())
            .spawn(move || writer_loop(&thread_shared))
        {
            Ok(handle) => Some(handle),
            Err(error) => {
                // Without the thread the writes are never carried out: the app still
                // runs, but its files stay as they are.
                tracing::error!(%error, "cannot start the writer thread");
                None
            }
        };
        Self { shared, handle }
    }
    /// The queue the app writes through.
    pub fn queue(&self) -> Arc<dyn WriteQueue> {
        Arc::new(Queue {
            shared: Arc::clone(&self.shared),
        })
    }
}

impl Default for ThreadWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ThreadWriter {
    /// Stops the thread and waits for it: no thread is left behind.
    fn drop(&mut self) {
        // The lock is taken **before** the flag is set and the thread is woken: a thread
        // that is between its check of the flag and its wait holds this lock, so the
        // drop waits for it and the wake-up cannot be lost. A thread that waits for
        // ever would keep the app from exiting.
        {
            let _queue = locked(&self.shared.queue);
            self.shared.shutdown.store(true, Ordering::Relaxed);
            self.shared.wake.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// The queue the app writes through.
struct Queue {
    /// What the thread and the queue share.
    shared: Arc<Shared>,
}

impl WriteQueue for Queue {
    /// Hands the write over. It never waits for the write.
    fn enqueue(&self, write: Box<dyn PreparedWrite>) {
        {
            let mut queue = locked(&self.shared.queue);
            queue.push_back(write);
        }
        self.shared.wake.notify_one();
    }

    /// The writes that failed since the last call.
    fn take_failures(&self) -> Vec<WriteFailure> {
        let mut failures = locked(&self.shared.failures);
        std::mem::take(&mut *failures)
    }
}

/// The writer thread: take the writes that arrived and carry them out.
fn writer_loop(shared: &Shared) {
    loop {
        let write = {
            let mut queue = locked(&shared.queue);
            loop {
                if let Some(write) = queue.pop_front() {
                    break Some(write);
                }
                if shared.shutdown.load(Ordering::Relaxed) {
                    break None;
                }
                queue = shared
                    .wake
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let Some(mut write) = write else {
            return;
        };
        let label = write.label().to_owned();
        if let Err(error) = write.carry_out() {
            tracing::warn!(%error, write = %label, "the write failed");
            locked(&shared.failures).push(WriteFailure {
                label,
                reason: error.to_string(),
            });
        }
    }
}

/// The status snapshot the diagnostics server reads.
pub struct StatusWrite {
    /// Where the snapshot goes.
    path: PathBuf,
    /// The snapshot.
    status: AppStatus,
}

impl StatusWrite {
    /// A write of the status snapshot to `path`.
    pub fn new(path: PathBuf, status: AppStatus) -> Self {
        Self { path, status }
    }
}

impl PreparedWrite for StatusWrite {
    fn label(&self) -> &str {
        STATUS_WRITE
    }

    fn carry_out(&mut self) -> Result<(), StorageError> {
        write_status(&self.path, &self.status).map_err(|error| StorageError::Io {
            path: self.path.clone(),
            reason: error.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    /// A write that counts how often it was carried out.
    struct CountingWrite {
        count: Arc<AtomicUsize>,
    }

    impl PreparedWrite for CountingWrite {
        fn label(&self) -> &str {
            "counting"
        }

        fn carry_out(&mut self) -> Result<(), StorageError> {
            self.count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn a_write_is_carried_out_on_the_writer_thread() {
        let writer = ThreadWriter::new();
        let count = Arc::new(AtomicUsize::new(0));
        let queue = writer.queue();
        queue.enqueue(Box::new(CountingWrite {
            count: Arc::clone(&count),
        }));
        let deadline = Instant::now() + Duration::from_secs(5);
        while count.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            count.load(Ordering::SeqCst),
            1,
            "the write was not carried out"
        );
    }

    /// A write that fails is reported, not swallowed.
    #[test]
    fn a_failed_write_is_reported() {
        struct FailingWrite;
        impl PreparedWrite for FailingWrite {
            fn label(&self) -> &str {
                "failing"
            }
            fn carry_out(&mut self) -> Result<(), StorageError> {
                Err(StorageError::NoProject)
            }
        }
        let writer = ThreadWriter::new();
        let queue = writer.queue();
        queue.enqueue(Box::new(FailingWrite));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut failures = Vec::new();
        while failures.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            failures = queue.take_failures();
        }
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert_eq!(failures[0].label, "failing");
    }

    /// The writer must not keep the app from exiting: the thread is woken and joined.
    #[test]
    fn the_writer_thread_is_stopped_when_the_writer_goes_away() {
        let start = Instant::now();
        let writer = ThreadWriter::new();
        let queue = writer.queue();
        drop(queue);
        drop(writer);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "the writer thread was not joined: {:?}",
            start.elapsed()
        );
    }
}
