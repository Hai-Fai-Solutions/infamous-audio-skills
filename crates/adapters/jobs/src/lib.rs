//! Worker pool for background jobs.
//!
//! The application layer describes what a job is ([`infamous_application::JobSpec`]) and what it
//! reports ([`infamous_application::JobEvent`]); this crate runs them. [`ThreadJobRunner`] is a
//! fixed pool of plain OS threads: it starts jobs in submission order, lets a job ask to be
//! stopped, throttles the progress a job reports, and survives a job that panics.
//!
//! Nothing here touches the application itself: a job owns everything it needs (`Send`), and the
//! pool never sees the session. The session stays on the main thread and takes the events out of
//! the pool with [`JobRunner::poll`], which never blocks.

mod runner;

pub use runner::ThreadJobRunner;
