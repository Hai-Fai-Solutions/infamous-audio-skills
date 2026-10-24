//! Undo and redo as snapshots of the project (spec S2).

use infamous_domain::Project;

/// The undo and redo stacks and the gesture that is being coalesced.
#[derive(Debug, Default)]
pub(crate) struct History {
    undo: Vec<Project>,
    redo: Vec<Project>,
    gesture: Option<Project>,
}

impl History {
    /// Most steps kept; the oldest is dropped first.
    pub(crate) const CAPACITY: usize = 200;

    /// An empty history.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Forgets all steps and any open gesture.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether a gesture is open, coalescing the edits that follow.
    pub(crate) fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    /// Remembers `current` as the state to return to; a second call before `end_gesture` is
    /// ignored.
    pub(crate) fn begin_gesture(&mut self, current: &Project) {
        if self.gesture.is_none() {
            self.gesture = Some(current.clone());
        }
    }

    /// Closes the gesture; records one step when the project differs from where it began.
    pub(crate) fn end_gesture(&mut self, current: &Project) -> bool {
        match self.gesture.take() {
            Some(before) if before != *current => {
                self.push_undo(before);
                self.redo.clear();
                true
            }
            _ => false,
        }
    }

    /// Drops the open gesture and hands back the project from its start; nothing is recorded.
    pub(crate) fn cancel_gesture(&mut self) -> Option<Project> {
        self.gesture.take()
    }

    /// Records the state before one edit.
    pub(crate) fn record(&mut self, before: Project) {
        self.push_undo(before);
        self.redo.clear();
    }

    fn push_undo(&mut self, snapshot: Project) {
        self.undo.push(snapshot);
        if self.undo.len() > Self::CAPACITY {
            self.undo.remove(0);
        }
    }

    /// The project the next undo would restore.
    pub(crate) fn undo_target(&self) -> Option<&Project> {
        self.undo.last()
    }

    /// Call after the engine accepted `undo_target`: moves `current` onto the redo stack.
    pub(crate) fn commit_undo(&mut self, current: Project) {
        self.undo.pop();
        self.redo.push(current);
    }

    /// The project the next redo would restore.
    pub(crate) fn redo_target(&self) -> Option<&Project> {
        self.redo.last()
    }

    /// Call after the engine accepted `redo_target`: moves `current` onto the undo stack.
    pub(crate) fn commit_redo(&mut self, current: Project) {
        self.redo.pop();
        self.push_undo(current);
    }

    /// Whether an undo would do something.
    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether a redo would do something.
    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_domain::{Project, ProjectName};
    use infamous_units::SampleRate;

    fn project(name: &str) -> Project {
        Project::new(ProjectName::new(name).unwrap(), SampleRate(48_000))
    }

    #[test]
    fn a_recorded_edit_can_be_undone_and_redone() {
        let mut h = History::new();
        h.record(project("a"));
        assert!(h.can_undo() && !h.can_redo());
        assert_eq!(h.undo_target(), Some(&project("a")));
        h.commit_undo(project("b"));
        assert!(!h.can_undo() && h.can_redo());
        assert_eq!(h.redo_target(), Some(&project("b")));
        h.commit_redo(project("a"));
        assert!(h.can_undo() && !h.can_redo());
    }

    #[test]
    fn a_new_edit_clears_the_redo_stack() {
        let mut h = History::new();
        h.record(project("a"));
        h.commit_undo(project("b"));
        h.record(project("c"));
        assert!(!h.can_redo());
    }

    #[test]
    fn a_gesture_records_one_step_only_when_something_changed() {
        let mut h = History::new();
        h.begin_gesture(&project("a"));
        h.begin_gesture(&project("zzz")); // a second begin does not replace the snapshot
        assert!(h.in_gesture());
        assert!(!h.end_gesture(&project("a")));
        assert!(!h.can_undo());
        h.begin_gesture(&project("a"));
        assert!(h.end_gesture(&project("b")));
        assert_eq!(h.undo_target(), Some(&project("a")));
        assert!(!h.in_gesture());
    }

    #[test]
    fn ending_a_gesture_that_never_began_does_nothing() {
        let mut h = History::new();
        assert!(!h.end_gesture(&project("a")));
    }

    #[test]
    fn cancelling_a_gesture_hands_back_its_start_and_records_nothing() {
        let mut h = History::new();
        let start = project("start");
        h.begin_gesture(&start);
        assert_eq!(h.cancel_gesture(), Some(start));
        assert!(!h.in_gesture());
        assert!(!h.can_undo());
        assert_eq!(h.cancel_gesture(), None, "nothing is open any more");
    }

    #[test]
    fn the_history_keeps_at_most_capacity_steps() {
        let mut h = History::new();
        for i in 0..(History::CAPACITY + 10) {
            h.record(project(&format!("p{i}")));
        }
        let mut n = 0;
        while h.undo_target().is_some() {
            h.commit_undo(project("x"));
            n += 1;
        }
        assert_eq!(n, History::CAPACITY);
    }

    #[test]
    fn clear_forgets_everything_including_a_gesture() {
        let mut h = History::new();
        h.record(project("a"));
        h.begin_gesture(&project("a"));
        h.clear();
        assert!(!h.can_undo() && !h.can_redo() && !h.in_gesture());
    }
}
