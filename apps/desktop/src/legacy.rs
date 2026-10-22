//! The legacy import form and its report.
//!
//! The form is plain Rust, so it is tested without a window: the panel in
//! [`crate::ui::legacy`] only shows it and carries the choices out.
//!
//! The import itself is the application's own command
//! ([`Command::ImportLegacyProject`]): this module decides what the command is and
//! what the report of the last import says.

use std::path::{Path, PathBuf};

use infamous_application::{Command, ImportReport};
use infamous_units::SampleRate;

use crate::flows::RATES;

/// What is missing from the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LegacyDraftError {
    /// No old project folder was chosen.
    #[error("choose the old project folder")]
    NoSource,
    /// No folder for the new project was chosen.
    #[error("choose where the new project should be saved")]
    NoFolder,
}

/// The import form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyDraft {
    /// The old project folder that is read.
    pub source: Option<PathBuf>,
    /// The folder the new project folder is created in.
    pub parent: Option<PathBuf>,
    /// Which of [`RATES`] the new project runs at.
    pub rate_index: usize,
}

impl Default for LegacyDraft {
    /// An empty form: nothing is chosen yet and the rate is the middle one.
    fn default() -> Self {
        Self {
            source: None,
            parent: None,
            rate_index: 1,
        }
    }
}

impl LegacyDraft {
    /// The command, or what is missing.
    pub fn finish(&self) -> Result<Command, LegacyDraftError> {
        let source = self.source.clone().ok_or(LegacyDraftError::NoSource)?;
        let parent = self.parent.clone().ok_or(LegacyDraftError::NoFolder)?;
        let rate = RATES.get(self.rate_index).copied().unwrap_or(48_000);
        Ok(Command::ImportLegacyProject {
            source,
            parent,
            sample_rate: SampleRate(rate),
        })
    }

    /// Where the destination dialog starts.
    ///
    /// The setting of the projects folder wins; without it the dialog starts in the
    /// home folder of the user.
    pub fn suggested_parent(&self, settings_dir: Option<&Path>, home: &Path) -> PathBuf {
        settings_dir.unwrap_or(home).to_path_buf()
    }
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportLine {
    /// Whether the line names something that was carried over.
    pub carried: bool,
    /// What the line says.
    pub text: String,
}

/// Carried items first, then the skipped ones with their reasons.
pub fn report_lines(report: &ImportReport) -> Vec<ReportLine> {
    report
        .carried
        .iter()
        .map(|carried| ReportLine {
            carried: true,
            text: carried.clone(),
        })
        .chain(report.skipped.iter().map(|skipped| ReportLine {
            carried: false,
            text: format!("{} — {}", skipped.item, skipped.reason),
        }))
        .collect()
}

/// Whether a line of the carried list is the count of the converted regions, not a file.
///
/// The scanner carries the audio files by name and pushes one line about the regions it
/// converted after them (`regions.json (3 regions)`, built by the `legacy-import`
/// adapter's `regions.rs`): it is carried and listed, but it is not an audio file.
fn is_regions_count(line: &str) -> bool {
    line.strip_prefix("regions.json (")
        .is_some_and(|rest| rest.ends_with("region)") || rest.ends_with("regions)"))
}

/// A one-sentence summary of the report.
pub fn report_summary(report: &ImportReport) -> String {
    let carried = report
        .carried
        .iter()
        .filter(|line| !is_regions_count(line))
        .count();
    let files = if carried == 1 {
        "1 audio file".to_owned()
    } else {
        format!("{carried} audio files")
    };
    let left = match report.skipped.len() {
        0 => "nothing was left behind".to_owned(),
        1 => "1 item left behind".to_owned(),
        many => format!("{many} items left behind"),
    };
    format!("{files} imported, {left}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::SkippedItem;
    use infamous_units::SampleRate;

    #[test]
    fn a_complete_draft_becomes_the_import_command() {
        let d = LegacyDraft {
            source: Some(PathBuf::from("/old/Song")),
            parent: Some(PathBuf::from("/new")),
            rate_index: 2,
        };
        assert_eq!(
            d.finish(),
            Ok(Command::ImportLegacyProject {
                source: PathBuf::from("/old/Song"),
                parent: PathBuf::from("/new"),
                sample_rate: SampleRate(96_000)
            })
        );
    }

    #[test]
    fn missing_choices_are_named() {
        assert_eq!(
            LegacyDraft::default().finish(),
            Err(LegacyDraftError::NoSource)
        );
        let d = LegacyDraft {
            source: Some(PathBuf::from("/old")),
            ..LegacyDraft::default()
        };
        assert_eq!(d.finish(), Err(LegacyDraftError::NoFolder));
        assert!(
            LegacyDraftError::NoSource
                .to_string()
                .contains("old project")
        );
    }

    #[test]
    fn the_destination_dialog_starts_in_the_projects_folder_or_home() {
        let d = LegacyDraft::default();
        assert_eq!(
            d.suggested_parent(Some(Path::new("/music")), Path::new("/home/me")),
            Path::new("/music")
        );
        assert_eq!(
            d.suggested_parent(None, Path::new("/home/me")),
            Path::new("/home/me")
        );
    }

    fn report(carried: &[&str], skipped: &[(&str, &str)]) -> ImportReport {
        ImportReport {
            carried: carried.iter().map(|s| (*s).to_owned()).collect(),
            skipped: skipped
                .iter()
                .map(|(i, r)| SkippedItem {
                    item: (*i).to_owned(),
                    reason: (*r).to_owned(),
                })
                .collect(),
        }
    }

    #[test]
    fn the_report_lists_what_came_along_and_what_stayed() {
        let lines = report_lines(&report(&["a.wav"], &[("beats.json", "later")]));
        assert_eq!(
            lines,
            vec![
                ReportLine {
                    carried: true,
                    text: "a.wav".into()
                },
                ReportLine {
                    carried: false,
                    text: "beats.json — later".into()
                },
            ]
        );
    }

    #[test]
    fn the_summary_counts_with_correct_plurals() {
        assert_eq!(
            report_summary(&report(&["a", "b", "c"], &[("x", "r"); 7])),
            "3 audio files imported, 7 items left behind"
        );
        assert_eq!(
            report_summary(&report(&["a"], &[("x", "r")])),
            "1 audio file imported, 1 item left behind"
        );
        assert_eq!(
            report_summary(&report(&[], &[])),
            "0 audio files imported, nothing was left behind"
        );
    }

    /// The carried list holds the audio files **and** one line about the regions the
    /// import converted (`regions.json (3 regions)`, pushed by the scanner). Only the
    /// files are audio files: without the regions line counted out, a real import of
    /// three files with regions would say "4 audio files".
    #[test]
    fn the_summary_does_not_count_the_regions_line_as_an_audio_file() {
        assert_eq!(
            report_summary(&report(
                &["a.wav", "b.wav", "c.wav", "regions.json (3 regions)"],
                &[("x", "r")]
            )),
            "3 audio files imported, 1 item left behind"
        );
        assert_eq!(
            report_summary(&report(&["kick.wav", "regions.json (1 region)"], &[])),
            "1 audio file imported, nothing was left behind"
        );
        // The line is still a carried line of the report: it is listed, not hidden.
        let lines = report_lines(&report(&["kick.wav", "regions.json (1 region)"], &[]));
        assert!(
            lines
                .iter()
                .any(|line| line.carried && line.text == "regions.json (1 region)"),
            "{lines:?}"
        );
    }
}
