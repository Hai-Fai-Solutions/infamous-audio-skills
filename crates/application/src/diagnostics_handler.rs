//! Handles the diagnostics commands (spec section 3).

use crate::{AppError, Command, CommandHandler, CommandId, Event, LogControl, LogStore};

/// Executes `GetLogSettings`, `SetLogSettings` and `QueryLogs`.
pub struct DiagnosticsHandler<C, S> {
    control: C,
    store: S,
}

impl<C: LogControl, S: LogStore> DiagnosticsHandler<C, S> {
    /// Handler using `control` for settings and `store` for queries.
    pub fn new(control: C, store: S) -> Self {
        Self { control, store }
    }
}

impl<C: LogControl, S: LogStore> CommandHandler for DiagnosticsHandler<C, S> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::GetLogSettings => Ok(vec![Event::LogSettingsReported(self.control.current())]),
            Command::SetLogSettings(settings) => {
                settings.validate()?;
                self.control.apply(settings).map_err(|e| AppError::Port {
                    port: "LogControl",
                    message: e.0,
                })?;
                Ok(vec![Event::LogSettingsChanged(settings.clone())])
            }
            Command::QueryLogs(query) => {
                query.validate()?;
                let directory = self.control.current().directory;
                let result = self
                    .store
                    .query(&directory, query)
                    .map_err(|e| AppError::Port {
                        port: "LogStore",
                        message: e.0,
                    })?;
                Ok(vec![Event::LogsQueried(result)])
            }
            other => Err(AppError::Port {
                port: "DiagnosticsHandler",
                message: format!("not a diagnostics command: {}", other.kind()),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeLogControl, FakeLogStore};
    use crate::{AppError, Command, CommandId, Event, LogQuery, LogSettings, SettingsError};
    use std::path::PathBuf;

    fn settings() -> LogSettings {
        LogSettings::with_directory(PathBuf::from("/var/log/infamous"))
    }

    fn handler(
        control: &FakeLogControl,
        store: &FakeLogStore,
    ) -> DiagnosticsHandler<FakeLogControl, FakeLogStore> {
        DiagnosticsHandler::new(control.clone(), store.clone())
    }

    #[test]
    fn get_reports_current_settings() {
        let control = FakeLogControl::new(settings());
        let events = handler(&control, &FakeLogStore::default())
            .handle(CommandId(1), &Command::GetLogSettings)
            .unwrap();
        assert_eq!(events, vec![Event::LogSettingsReported(settings())]);
    }

    #[test]
    fn valid_settings_are_applied_and_announced() {
        let control = FakeLogControl::new(settings());
        let new = LogSettings {
            level: crate::LogLevel::Debug,
            ..settings()
        };
        let events = handler(&control, &FakeLogStore::default())
            .handle(CommandId(1), &Command::SetLogSettings(new.clone()))
            .unwrap();
        assert_eq!(events, vec![Event::LogSettingsChanged(new.clone())]);
        assert_eq!(control.applied(), vec![new]);
    }

    #[test]
    fn invalid_settings_are_rejected_and_not_applied() {
        let control = FakeLogControl::new(settings());
        let bad = LogSettings {
            retention_days: 0,
            ..settings()
        };
        let result = handler(&control, &FakeLogStore::default())
            .handle(CommandId(1), &Command::SetLogSettings(bad));
        assert_eq!(
            result,
            Err(AppError::InvalidSettings(
                SettingsError::RetentionOutOfRange(0)
            ))
        );
        assert!(control.applied().is_empty());
        assert_eq!(control.current(), settings());
    }

    #[test]
    fn adapter_failure_becomes_port_error() {
        let control = FakeLogControl::new(settings());
        control.fail_with("disk full");
        let result = handler(&control, &FakeLogStore::default())
            .handle(CommandId(1), &Command::SetLogSettings(settings()));
        assert_eq!(
            result,
            Err(AppError::Port {
                port: "LogControl",
                message: "disk full".into()
            })
        );
        assert_eq!(control.current(), settings());
        assert!(control.applied().is_empty());
    }

    #[test]
    fn query_reads_from_the_active_log_directory() {
        let control = FakeLogControl::new(settings());
        let store = FakeLogStore::default();
        let events = handler(&control, &store)
            .handle(CommandId(1), &Command::QueryLogs(LogQuery::recent()))
            .unwrap();
        assert!(matches!(events.as_slice(), [Event::LogsQueried(_)]));
        assert_eq!(
            store.queried_directories(),
            vec![PathBuf::from("/var/log/infamous")]
        );
    }

    #[test]
    fn invalid_query_is_rejected_before_reading() {
        let control = FakeLogControl::new(settings());
        let store = FakeLogStore::default();
        let query = LogQuery {
            limit: 0,
            ..LogQuery::recent()
        };
        let result = handler(&control, &store).handle(CommandId(1), &Command::QueryLogs(query));
        assert!(matches!(result, Err(AppError::InvalidQuery(_))));
        assert!(store.queried_directories().is_empty());
    }
}
