//! What happens when the user closes the window.
//!
//! The decision is taken from the model alone, so it can be tested headless: the window
//! asks, the model answers, and the view acts on the answer.

use crate::model::AppModel;

/// The window's response to a close request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDecision {
    /// Nothing to lose: close.
    CloseNow,
    /// Unsaved changes: offer Save, Discard and Cancel.
    AskSaveOrDiscard,
    /// Background work is running: offer to wait or cancel it and quit.
    AskJobsRunning,
}

/// Decides from the model alone.
///
/// The unsaved changes come first: a project that is not saved is worth more to the
/// user than a job that is running, so the save question is asked before the job one.
pub fn decide(model: &AppModel) -> CloseDecision {
    if model.project.as_ref().is_some_and(|p| p.dirty) {
        CloseDecision::AskSaveOrDiscard
    } else if !model.jobs.is_empty() {
        CloseDecision::AskJobsRunning
    } else {
        CloseDecision::CloseNow
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{Event, JobId, JobKind};
    use infamous_domain::{Project, ProjectName};
    use infamous_units::SampleRate;
    use std::path::PathBuf;

    fn open(m: &mut AppModel) {
        let p = Project::new(ProjectName::new("S").unwrap(), SampleRate(48_000));
        m.apply(&Event::ProjectOpened {
            project: Box::new(p),
            path: PathBuf::from("/m/S.infamous"),
            read_only: false,
        });
    }

    #[test]
    fn nothing_open_or_everything_saved_closes_at_once() {
        let mut m = AppModel::new(Default::default());
        assert_eq!(decide(&m), CloseDecision::CloseNow);
        open(&mut m);
        assert_eq!(decide(&m), CloseDecision::CloseNow);
    }

    #[test]
    fn unsaved_changes_ask_first() {
        let mut m = AppModel::new(Default::default());
        open(&mut m);
        m.apply(&Event::DirtyChanged(true));
        assert_eq!(decide(&m), CloseDecision::AskSaveOrDiscard);
    }

    #[test]
    fn running_jobs_are_mentioned_only_when_nothing_else_needs_asking() {
        let mut m = AppModel::new(Default::default());
        open(&mut m);
        m.apply(&Event::JobStarted {
            id: JobId(1),
            kind: JobKind::EXPORT_MIX,
            label: "Export".into(),
        });
        assert_eq!(decide(&m), CloseDecision::AskJobsRunning);
        m.apply(&Event::DirtyChanged(true));
        assert_eq!(decide(&m), CloseDecision::AskSaveOrDiscard);
    }
}
