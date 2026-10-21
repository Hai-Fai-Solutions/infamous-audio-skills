//! Ports for the one-way import of an old Python project (spec S16).
//!
//! The scanner only looks at the old project: it never copies and never modifies anything.
//! What it found is a [`LegacyPlan`]: the name the new project gets, the audio files that
//! are carried over and the [`ImportReport`] that says what was left behind and why.

use std::path::{Path, PathBuf};

use infamous_domain::ProjectName;

use crate::ports::PortError;

/// One thing the old project held that is not carried over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedItem {
    /// What was left behind.
    pub item: String,
    /// Why it was left behind.
    pub reason: String,
}

/// What an import carried over and what it left behind.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportReport {
    /// The files that were carried over.
    pub carried: Vec<String>,
    /// The things that were left behind, each with the reason.
    pub skipped: Vec<SkippedItem>,
}

/// What the scanner found in an old project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyPlan {
    /// The name the new project gets; it is a valid name, or the scanner refused the
    /// folder.
    pub name: ProjectName,
    /// The audio files of the old project that are carried over.
    pub audio_files: Vec<PathBuf>,
    /// What is carried over and what is left behind.
    pub report: ImportReport,
}

/// Looks at an old project folder and says what could be carried over.
///
/// The scanner never copies and never modifies the old project: the session does what a
/// user would do by hand and creates a new project from the plan.
pub trait LegacyScanner {
    /// Looks at the old project in `source`.
    fn scan(&self, source: &Path) -> Result<LegacyPlan, PortError>;
}
