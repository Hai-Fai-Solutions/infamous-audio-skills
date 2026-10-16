//! Plugin catalog adapter: finds plugin bundles, verifies first-party ones, installs, enables and
//! disables them, and keeps the crash list.

mod layout;
mod manifest;
mod scanner;

pub use layout::PluginDirs;
pub use manifest::{MANIFEST_FILE, Manifest, ManifestEntry, hash_bundle};
pub use scanner::{BundleScanner, ScanError, ScanReport, ScannedPlugin, parse_report};
