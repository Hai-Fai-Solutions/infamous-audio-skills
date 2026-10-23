//! The desktop app of the Rust rewrite: its composition root and everything the window needs.
//!
//! The crate is a library first: the whole app is built by [`bootstrap::build`], which returns
//! a [`bootstrap::Runtime`] that owns the application, the audio engine and the plugin catalog.
//! The binary in `src/main.rs` only parses the command line and starts the window.
//!
//! The crate has a `gui` feature (on by default). It pulls in `vizia`, `rfd` and the
//! `ui-kit` GUI feature, and holds the window ([`ui`]). Everything else — the options,
//! the shortcut table, the close policy and the dialogs — is plain Rust above `ui/`
//! and builds and tests without the `gui` feature, in seconds and without the Skia
//! download. That is what makes the headless test of `tests/headless.rs` fast.

use clap::Parser;

pub mod bindings;
pub mod bootstrap;
pub mod catalog;
pub mod close_policy;
pub mod controls;
pub mod dialogs;
pub mod editor;
pub mod export;
pub mod flows;
pub mod legacy;
pub mod model;
pub mod options;
pub mod paths;
pub mod plugin_rows;
pub mod pump;
pub mod rack;
pub mod region_strip;
pub mod settings_draft;
pub mod shortcuts;
pub mod transport;
#[cfg(feature = "gui")]
pub mod ui;
pub mod writer;

pub use bootstrap::{Options, Runtime, build};
pub use catalog::SharedCatalog;
pub use close_policy::CloseDecision;
pub use export::OfflineMixExporter;
pub use options::Cli;
pub use paths::{Paths, XdgDirs};
pub use pump::{AUTOSAVE_EVERY, Clock, Pump, STATUS_EVERY, SystemClock};

/// Runs the desktop app with the given command line arguments.
///
/// The arguments are the ones after the program name, exactly as `clap` expects them.
pub fn run(args: impl Iterator<Item = std::ffi::OsString>) -> anyhow::Result<()> {
    let cli = Cli::parse_from(args);
    start(cli)
}

/// Builds the app and opens the window.
#[cfg(feature = "gui")]
fn start(cli: Cli) -> anyhow::Result<()> {
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::PathBuf::from("/"));
    let xdg = XdgDirs {
        config: std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from),
        state: std::env::var_os("XDG_STATE_HOME").map(std::path::PathBuf::from),
    };
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(|| home.clone());
    let runtime = build(cli.to_bootstrap(std::env::consts::OS, &home, &xdg, &exe_dir))?;
    ui::launch(runtime, &cli, &home)
}

/// The build without the window: there is nothing to show.
#[cfg(not(feature = "gui"))]
fn start(_cli: Cli) -> anyhow::Result<()> {
    anyhow::bail!(
        "this build of infamous-audio-desktop has no window: build it with the `gui` feature"
    )
}
