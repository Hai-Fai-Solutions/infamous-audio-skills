//! Executes the plugin catalog commands against the `PluginCatalog` port.

use crate::command::{Command, CommandId};
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;
use crate::plugin_ports::PluginCatalog;
use crate::ports::PortError;

/// Drives the plugin catalog: listing, scanning, installing, enabling and removing plugins.
pub struct PluginHandler<C> {
    catalog: C,
}

fn port(error: PortError) -> AppError {
    AppError::Port {
        port: "PluginCatalog",
        message: error.0,
    }
}

impl<C: PluginCatalog> PluginHandler<C> {
    /// A handler driving `catalog`.
    pub fn new(catalog: C) -> Self {
        Self { catalog }
    }
}

impl<C: PluginCatalog> CommandHandler for PluginHandler<C> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::ListPlugins => Ok(vec![Event::PluginsListed(self.catalog.list())]),
            Command::RescanPlugins => {
                let plugins = self.catalog.rescan().map_err(port)?;
                Ok(vec![Event::PluginsRescanned(plugins)])
            }
            Command::InstallPlugin(id) => {
                self.catalog.install(id).map_err(port)?;
                Ok(vec![Event::PluginInstalled(id.clone())])
            }
            Command::UninstallPlugin(id) => {
                self.catalog.uninstall(id).map_err(port)?;
                Ok(vec![Event::PluginUninstalled(id.clone())])
            }
            Command::SetPluginEnabled { id, enabled } => {
                self.catalog.set_enabled(id, *enabled).map_err(port)?;
                Ok(vec![Event::PluginEnabledChanged {
                    id: id.clone(),
                    enabled: *enabled,
                }])
            }
            other => Err(AppError::Port {
                port: "PluginHandler",
                message: format!("not a plugin command: {}", other.kind()),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::CommandId;
    use crate::fakes::{CatalogCall, FakePluginCatalog};
    use crate::plugin_ports::{PluginInfo, PluginOrigin, PluginStatus};
    use infamous_domain::PluginId;

    fn info(id: &str, status: PluginStatus) -> PluginInfo {
        PluginInfo {
            id: PluginId(id.to_owned()),
            name: id.to_owned(),
            vendor: "vendor".into(),
            version: "1.0".into(),
            description: None,
            features: Vec::new(),
            origin: PluginOrigin::FirstParty,
            status,
            update_available: None,
        }
    }

    fn catalog() -> FakePluginCatalog {
        FakePluginCatalog::with_plugins(vec![
            info("com.example.new", PluginStatus::Available),
            info("com.example.on", PluginStatus::Enabled),
        ])
    }

    #[test]
    fn listing_and_rescanning_report_the_catalog_contents() {
        let fake = catalog();
        let probe = fake.clone();
        let mut handler = PluginHandler::new(fake);
        let listed = handler.handle(CommandId(1), &Command::ListPlugins).unwrap();
        assert!(matches!(
            listed.as_slice(),
            [Event::PluginsListed(plugins)] if plugins.len() == 2
        ));
        let rescanned = handler
            .handle(CommandId(2), &Command::RescanPlugins)
            .unwrap();
        assert!(matches!(
            rescanned.as_slice(),
            [Event::PluginsRescanned(plugins)] if plugins.len() == 2
        ));
        // `list` reads the port without recording; `rescan` reaches it.
        assert_eq!(probe.calls(), vec![CatalogCall::Rescan]);
    }

    #[test]
    fn install_enable_and_uninstall_reach_the_catalog_in_order() {
        let fake = catalog();
        let probe = fake.clone();
        let mut handler = PluginHandler::new(fake);
        let id = PluginId("com.example.new".into());
        handler
            .handle(CommandId(1), &Command::InstallPlugin(id.clone()))
            .unwrap();
        handler
            .handle(
                CommandId(2),
                &Command::SetPluginEnabled {
                    id: id.clone(),
                    enabled: true,
                },
            )
            .unwrap();
        handler
            .handle(CommandId(3), &Command::UninstallPlugin(id.clone()))
            .unwrap();
        assert_eq!(
            probe.calls(),
            vec![
                CatalogCall::Install(id.clone()),
                CatalogCall::SetEnabled(id.clone(), true),
                CatalogCall::Uninstall(id),
            ]
        );
    }

    #[test]
    fn a_catalog_failure_becomes_a_port_error_and_reports_nothing() {
        let fake = catalog();
        fake.fail_with("disk full");
        let mut handler = PluginHandler::new(fake);
        let error = handler
            .handle(CommandId(1), &Command::RescanPlugins)
            .unwrap_err();
        assert_eq!(
            error,
            AppError::Port {
                port: "PluginCatalog",
                message: "disk full".into(),
            }
        );
    }

    #[test]
    fn an_engine_command_is_not_accepted_by_the_plugin_handler() {
        let mut handler = PluginHandler::new(catalog());
        let error = handler.handle(CommandId(1), &Command::Play).unwrap_err();
        assert!(matches!(
            error,
            AppError::Port {
                port: "PluginHandler",
                ..
            }
        ));
    }
}
