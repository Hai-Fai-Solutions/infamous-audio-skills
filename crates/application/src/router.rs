//! Sends each command to the handler responsible for it.

use crate::command::{Command, CommandId, CommandTarget};
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;

/// Routes by [`Command::target`].
pub struct RouterHandler<D, E> {
    diagnostics: D,
    engine: E,
}

impl<D: CommandHandler, E: CommandHandler> RouterHandler<D, E> {
    /// A router over the diagnostics and engine handlers.
    pub fn new(diagnostics: D, engine: E) -> Self {
        Self {
            diagnostics,
            engine,
        }
    }
}

impl<D: CommandHandler, E: CommandHandler> CommandHandler for RouterHandler<D, E> {
    fn handle(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command.target() {
            CommandTarget::Diagnostics => self.diagnostics.handle(id, command),
            CommandTarget::Engine => self.engine.handle(id, command),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeEngine, FakeLogControl, FakeLogStore};
    use crate::{DiagnosticsHandler, EngineHandler, LogSettings};
    use std::path::PathBuf;

    #[test]
    fn commands_go_to_the_handler_of_their_target() {
        let control = FakeLogControl::new(LogSettings::with_directory(PathBuf::from("/logs")));
        let engine = FakeEngine::new();
        let mut router = RouterHandler::new(
            DiagnosticsHandler::new(control, FakeLogStore::default()),
            EngineHandler::new(engine.clone()),
        );
        let events = router
            .handle(CommandId(1), &Command::GetLogSettings)
            .unwrap();
        assert!(matches!(events.as_slice(), [Event::LogSettingsReported(_)]));
        let events = router.handle(CommandId(2), &Command::Play).unwrap();
        assert_eq!(events, vec![Event::Played]);
        assert_eq!(engine.calls().len(), 1);
    }
}
