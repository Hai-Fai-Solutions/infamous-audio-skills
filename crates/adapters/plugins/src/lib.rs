//! Plugin catalog adapter: finds plugin bundles, verifies first-party ones, installs, enables and
//! disables them, and keeps the crash list.

mod catalog;
mod layout;
mod ledger;
mod manifest;
mod process_scanner;
mod scanner;
mod state;

pub use catalog::{CatalogConfig, FolderCatalog, SCAN_PARALLELISM};
pub use layout::{PluginDirs, UnsupportedPlatform};
pub use manifest::{MANIFEST_FILE, Manifest, ManifestEntry, hash_bundle};
pub use process_scanner::{DEFAULT_SCAN_TIMEOUT, ProcessScanner};
pub use scanner::{BundleScanner, ScanError, ScanReport, ScannedPlugin, parse_report};
