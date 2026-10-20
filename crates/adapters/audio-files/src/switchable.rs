//! One source opener for the engine that follows the open project's `cache/` folder.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use infamous_application::{CacheLocation, PortError, SourceOpener, SourceReader};
use infamous_domain::CacheKey;

use crate::FileSourceCache;

/// Opens prepared sources from the directory it was last pointed at.
///
/// The engine takes one opener when it is built, but every project has its own `cache/`
/// folder: the session points this store at the folder of the project that is open. The
/// directory is shared between the threads that own the engine and the session, so it
/// sits behind a lock.
#[derive(Debug, Clone, Default)]
pub struct SwitchableSourceStore {
    directory: Arc<Mutex<Option<PathBuf>>>,
}

impl SwitchableSourceStore {
    /// A store pointing nowhere.
    pub fn new() -> Self {
        Self::default()
    }

    /// The directory the store points at, if any.
    fn directory(&self) -> Option<PathBuf> {
        self.directory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl CacheLocation for SwitchableSourceStore {
    fn use_directory(&self, directory: Option<PathBuf>) {
        *self
            .directory
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = directory;
    }
}

impl SourceOpener for SwitchableSourceStore {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        match self.directory() {
            Some(dir) => FileSourceCache::new(dir).open(key),
            None => Err(PortError("no project is open".into())),
        }
    }
}
