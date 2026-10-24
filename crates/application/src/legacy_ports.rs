//! Ports for the one-way import of an old Python project (spec S16).
//!
//! The scanner only looks at the old project: it never copies and never modifies anything.
//! What it found is a [`LegacyPlan`]: the name the new project gets, the audio files that
//! are carried over, the [`LegacyRegion`]s it holds and the [`ImportReport`] that says what
//! was left behind and why.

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

/// One region of the old project, already converted to the new project's terms.
///
/// The scanner does the conversion: the old `regions.json` holds **beat positions**
/// (`start_beat`/`end_beat`, interpolated over `beats.json` when there is tempo data, otherwise
/// the stored `anchor_start_seconds`/`anchor_end_seconds`) and an old palette hex string for its
/// colour. What the session needs is seconds and a palette index, so the floats and the index live
/// here.
#[derive(Debug, Clone, PartialEq)] // Not `Eq`: the times are floats.
pub struct LegacyRegion {
    /// The old region's name; a name the rule refuses falls back to `Region <id>`.
    pub name: String,
    /// The palette entry (0…7) the old colour was mapped to; out of range falls back to the
    /// region's default colour.
    pub colour: u8,
    /// Where it starts, in seconds of the old audio.
    pub start_seconds: f64,
    /// Where it ends, in seconds of the old audio.
    pub end_seconds: f64,
    /// The old `loop` flag: whether the region's export offers repetitions.
    pub looping: bool,
    /// The stems the old region renders, as the old file names (`drums.wav`); each is matched
    /// against the files the import carries over, and its stem id is filled in when that import
    /// job lands. A name no carried file has is dropped with a report line by the scanner.
    pub stem_files: Vec<String>,
}

/// What the scanner found in an old project folder.
// Not `Eq`: `regions` holds floats.
#[derive(Debug, Clone, PartialEq)]
pub struct LegacyPlan {
    /// The name the new project gets; it is a valid name, or the scanner refused the
    /// folder.
    pub name: ProjectName,
    /// The audio files of the old project that are carried over.
    pub audio_files: Vec<PathBuf>,
    /// What is carried over and what is left behind.
    pub report: ImportReport,
    /// The old project's regions, already in seconds and with a palette colour.
    pub regions: Vec<LegacyRegion>,
}

/// Looks at an old project folder and says what could be carried over.
///
/// The scanner never copies and never modifies the old project: the session does what a
/// user would do by hand and creates a new project from the plan.
pub trait LegacyScanner {
    /// Looks at the old project in `source`.
    fn scan(&self, source: &Path) -> Result<LegacyPlan, PortError>;
}
