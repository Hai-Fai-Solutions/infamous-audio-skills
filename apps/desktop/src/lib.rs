//! The desktop app of the Rust rewrite: its composition root and everything the window needs.
//!
//! The crate is a library first: the whole app is built by [`bootstrap::build`], which returns
//! a [`bootstrap::Runtime`] that owns the application, the audio engine and the plugin catalog.
//! The binary in `src/main.rs` only parses the command line and starts the window (Task 28).
//!
//! The crate has a `gui` feature (on by default). It is empty for now: Task 28 makes it pull
//! in `vizia`, `rfd` and the `ui-kit` GUI feature. Without it the crate builds and tests in
//! seconds and without the Skia download, which is what makes the headless test of
//! `tests/headless.rs` fast.

pub mod bootstrap;
pub mod catalog;
pub mod export;
pub mod model;
pub mod paths;
pub mod pump;

pub use bootstrap::{Options, Runtime, build};
pub use catalog::SharedCatalog;
pub use export::OfflineMixExporter;
pub use paths::{Paths, XdgDirs};
pub use pump::{AUTOSAVE_EVERY, Clock, Pump, STATUS_EVERY, SystemClock};

/// Runs the desktop app with the given command line arguments.
///
/// The window arrives with Task 28; until then this does nothing and says so.
pub fn run(_args: impl Iterator<Item = std::ffi::OsString>) -> anyhow::Result<()> {
    Ok(())
}
