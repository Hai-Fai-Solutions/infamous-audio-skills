//! One plugin catalog shared by the plugin handler and the engine's plugin resolver.
//!
//! The catalog answers two questions: "what plugins are there?" (the plugin handler) and
//! "where is the file of this plugin?" (the engine, which loads it). Both must see the same
//! folder, so one [`FolderCatalog`] is shared and wrapped in an [`Arc`].

use std::sync::Arc;

use infamous_adapter_plugins::FolderCatalog;
use infamous_application::{
    LocateError, PluginCatalog, PluginInfo, PluginLocation, PluginLocator, PortError,
};
use infamous_domain::PluginId;

/// `Arc<FolderCatalog>` that is both halves of the catalog port.
#[derive(Clone)]
pub struct SharedCatalog(pub Arc<FolderCatalog>);

impl PluginLocator for SharedCatalog {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        self.0.locate(id)
    }
}

impl PluginCatalog for SharedCatalog {
    fn list(&self) -> Vec<PluginInfo> {
        self.0.list()
    }

    fn rescan(&self) -> Result<Vec<PluginInfo>, PortError> {
        self.0.rescan()
    }

    fn install(&self, id: &PluginId) -> Result<(), PortError> {
        self.0.install(id)
    }

    fn uninstall(&self, id: &PluginId) -> Result<(), PortError> {
        self.0.uninstall(id)
    }

    fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), PortError> {
        self.0.set_enabled(id, enabled)
    }
}
