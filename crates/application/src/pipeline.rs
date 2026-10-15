//! Command pipeline: middleware decorators around one command handler (spec section 3.1).

use crate::{AppError, Command, CommandId, Event};

/// Executes commands. Exactly one handler sits at the end of a pipeline.
pub trait CommandHandler {
    /// Handles `command`; on error, state must be unchanged.
    fn handle(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError>;
}

/// A decorator around the rest of the pipeline (tracing, metrics, later audit and usage).
pub trait Middleware {
    /// Handles `command`, usually by calling `next.run(id, command)` once.
    fn handle(
        &mut self,
        id: CommandId,
        command: &Command,
        next: Next<'_>,
    ) -> Result<Vec<Event>, AppError>;
}

/// The remaining middleware and the handler.
pub struct Next<'a> {
    rest: &'a mut [Box<dyn Middleware>],
    handler: &'a mut dyn CommandHandler,
}

impl Next<'_> {
    /// Passes the command to the next middleware, or to the handler if none is left.
    pub fn run(self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match self.rest.split_first_mut() {
            Some((first, rest)) => first.handle(
                id,
                command,
                Next {
                    rest,
                    handler: self.handler,
                },
            ),
            None => self.handler.handle(id, command),
        }
    }
}

/// Middleware chain plus handler.
pub struct Pipeline {
    middleware: Vec<Box<dyn Middleware>>,
    handler: Box<dyn CommandHandler>,
}

impl Pipeline {
    /// Pipeline with no middleware.
    pub fn new(handler: impl CommandHandler + 'static) -> Self {
        Self {
            middleware: Vec::new(),
            handler: Box::new(handler),
        }
    }

    /// Adds middleware inside the ones added before it (first added = outermost).
    #[must_use]
    pub fn with(mut self, middleware: impl Middleware + 'static) -> Self {
        self.middleware.push(Box::new(middleware));
        self
    }

    /// Runs `command` through all middleware and the handler.
    pub fn dispatch(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        Next {
            rest: &mut self.middleware,
            handler: self.handler.as_mut(),
        }
        .run(id, command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppError, Command, CommandId, Event, PortError};
    use std::cell::RefCell;
    use std::rc::Rc;

    type Log = Rc<RefCell<Vec<String>>>;

    struct Recording {
        name: &'static str,
        log: Log,
    }

    impl Middleware for Recording {
        fn handle(
            &mut self,
            id: CommandId,
            command: &Command,
            next: Next<'_>,
        ) -> Result<Vec<Event>, AppError> {
            self.log
                .borrow_mut()
                .push(format!("{}-before-{}", self.name, id.0));
            let result = next.run(id, command);
            self.log.borrow_mut().push(format!("{}-after", self.name));
            result
        }
    }

    struct Refuse;

    impl Middleware for Refuse {
        fn handle(
            &mut self,
            _: CommandId,
            _: &Command,
            _: Next<'_>,
        ) -> Result<Vec<Event>, AppError> {
            Err(AppError::Port {
                port: "Refuse",
                message: PortError("no".into()).0,
            })
        }
    }

    struct Handler {
        log: Log,
    }

    impl CommandHandler for Handler {
        fn handle(&mut self, _: CommandId, _: &Command) -> Result<Vec<Event>, AppError> {
            self.log.borrow_mut().push("handler".into());
            Ok(vec![])
        }
    }

    #[test]
    fn middleware_runs_outermost_first_around_the_handler() {
        let log: Log = Rc::default();
        let mut pipeline = Pipeline::new(Handler { log: log.clone() })
            .with(Recording {
                name: "a",
                log: log.clone(),
            })
            .with(Recording {
                name: "b",
                log: log.clone(),
            });
        pipeline
            .dispatch(CommandId(3), &Command::GetLogSettings)
            .unwrap();
        assert_eq!(
            *log.borrow(),
            ["a-before-3", "b-before-3", "handler", "b-after", "a-after"]
        );
    }

    #[test]
    fn middleware_can_stop_a_command_before_the_handler() {
        let log: Log = Rc::default();
        let mut pipeline = Pipeline::new(Handler { log: log.clone() }).with(Refuse);
        assert!(
            pipeline
                .dispatch(CommandId(1), &Command::GetLogSettings)
                .is_err()
        );
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn application_numbers_commands_from_one() {
        let log: Log = Rc::default();
        let pipeline = Pipeline::new(Handler { log: log.clone() }).with(Recording {
            name: "m",
            log: log.clone(),
        });
        let mut app = crate::Application::new(pipeline);
        app.execute(Command::GetLogSettings).unwrap();
        app.execute(Command::GetLogSettings).unwrap();
        let ids: Vec<String> = log
            .borrow()
            .iter()
            .filter(|e| e.starts_with("m-before"))
            .cloned()
            .collect();
        assert_eq!(ids, ["m-before-1", "m-before-2"]);
    }
}
