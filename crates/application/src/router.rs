//! Sends each command to the handler responsible for it.

use crate::command::{Command, CommandId, CommandTarget};
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;

/// Routes by [`Command::target`].
pub struct RouterHandler<D, E, P> {
    diagnostics: D,
    engine: E,
    plugins: P,
}

impl<D: CommandHandler, E: CommandHandler, P: CommandHandler> RouterHandler<D, E, P> {
    /// A router over the diagnostics, engine and plugin handlers.
    pub fn new(diagnostics: D, engine: E, plugins: P) -> Self {
        Self {
            diagnostics,
            engine,
            plugins,
        }
    }
}

impl<D: CommandHandler, E: CommandHandler, P: CommandHandler> CommandHandler
    for RouterHandler<D, E, P>
{
    fn handle(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command.target() {
            CommandTarget::Diagnostics => self.diagnostics.handle(id, command),
            CommandTarget::Session => self.engine.handle(id, command),
            CommandTarget::Plugins => self.plugins.handle(id, command),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{CatalogCall, FakeEngine, FakeLogControl, FakeLogStore, FakePluginCatalog};
    use crate::{DiagnosticsHandler, LogSettings, PluginHandler, SessionHandler};
    use std::path::PathBuf;

    #[test]
    fn commands_go_to_the_handler_of_their_target() {
        let control = FakeLogControl::new(LogSettings::with_directory(PathBuf::from("/logs")));
        let engine = FakeEngine::new();
        let mut router = RouterHandler::new(
            DiagnosticsHandler::new(control, FakeLogStore::default()),
            SessionHandler::new(engine.clone()),
            PluginHandler::new(FakePluginCatalog::default()),
        );
        let events = router
            .handle(CommandId(1), &Command::GetLogSettings)
            .unwrap();
        assert!(matches!(events.as_slice(), [Event::LogSettingsReported(_)]));
        let events = router.handle(CommandId(2), &Command::Play).unwrap();
        assert_eq!(events, vec![Event::Played]);
        assert_eq!(engine.calls().len(), 1);
    }

    #[test]
    fn plugin_commands_go_to_the_plugin_handler() {
        let catalog = FakePluginCatalog::default();
        let probe = catalog.clone();
        let mut router = RouterHandler::new(
            DiagnosticsHandler::new(
                FakeLogControl::new(LogSettings::with_directory(PathBuf::from("/logs"))),
                FakeLogStore::default(),
            ),
            SessionHandler::new(FakeEngine::new()),
            PluginHandler::new(catalog),
        );
        let events = router
            .handle(CommandId(3), &Command::RescanPlugins)
            .unwrap();
        assert!(matches!(events.as_slice(), [Event::PluginsRescanned(_)]));
        assert_eq!(probe.calls(), vec![CatalogCall::Rescan]);
    }
}
