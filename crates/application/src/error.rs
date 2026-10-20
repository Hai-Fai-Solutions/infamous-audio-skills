//! Errors returned by `Application::execute`. A failed command changes nothing.

use infamous_domain::{GraphError, ProjectError, StemId};

use crate::diagnostics::{QueryError, SettingsError};

/// Why a command failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    /// Log settings failed validation.
    #[error("invalid log settings")]
    InvalidSettings(#[from] SettingsError),
    /// Log query failed validation.
    #[error("invalid log query")]
    InvalidQuery(#[from] QueryError),
    /// The graph or a mix value failed validation.
    #[error("invalid graph")]
    InvalidGraph(#[from] GraphError),
    /// No such stem in the loaded graph.
    #[error("unknown stem {0:?}")]
    UnknownStem(StemId),
    /// An adapter behind a port failed.
    #[error("{port} failed: {message}")]
    Port {
        /// Name of the port.
        port: &'static str,
        /// Adapter error message.
        message: String,
    },
    /// An edit of the project was refused.
    #[error("{0}")]
    Project(ProjectError),
    /// The command needs an open project.
    #[error("no project is open")]
    NoProject,
}

impl From<ProjectError> for AppError {
    fn from(error: ProjectError) -> Self {
        match error {
            ProjectError::Graph(graph) => Self::InvalidGraph(graph),
            ProjectError::UnknownStem(stem) => Self::UnknownStem(stem),
            other => Self::Project(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_errors_map_onto_the_app_errors_the_ui_already_knows() {
        use infamous_domain::{GraphError, ProjectError};
        assert_eq!(
            AppError::from(ProjectError::UnknownStem(StemId(4))),
            AppError::UnknownStem(StemId(4))
        );
        assert_eq!(
            AppError::from(ProjectError::Graph(GraphError::PanOutOfRange(StemId(1)))),
            AppError::InvalidGraph(GraphError::PanOutOfRange(StemId(1)))
        );
        assert_eq!(
            AppError::from(ProjectError::TooManyStems),
            AppError::Project(ProjectError::TooManyStems)
        );
    }
}
