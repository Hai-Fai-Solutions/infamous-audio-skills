//! Settings adapter: the `settings.toml` file the app reads at startup and writes on change.
//!
//! A hand-edited or damaged file never stops the app from starting: a missing file gives the
//! defaults, a file that cannot be parsed is moved aside (never deleted) and a value of the wrong
//! type falls back to its default with a warning that names it.

mod file;
mod mapping;

pub use file::{FileSettings, LoadedSettings, UnsupportedPlatform, default_settings_path};
