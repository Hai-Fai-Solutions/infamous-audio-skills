//! The application's single entry point (spec section 2).

use crate::{AppError, Command, CommandId, Event, Pipeline};

/// Owns the command pipeline and numbers every command.
pub struct Application {
    pipeline: Pipeline,
    next_id: u64,
}

impl Application {
    /// Application running commands through `pipeline`.
    pub fn new(pipeline: Pipeline) -> Self {
        Self {
            pipeline,
            next_id: 1,
        }
    }

    /// Executes one command. On error nothing changed.
    pub fn execute(&mut self, command: Command) -> Result<Vec<Event>, AppError> {
        let id = CommandId(self.next_id);
        self.next_id += 1;
        self.pipeline.dispatch(id, &command)
    }
}
