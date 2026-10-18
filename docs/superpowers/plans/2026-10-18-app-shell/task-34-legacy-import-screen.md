# Task 34 — Legacy import screen

> Task 34 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) and
> `api-inventory.md` first.
>
> **Depends on:** Task 33 · **Can run in parallel with:** none · **Shared files (append conflicts possible):** desktop hot spots (lib.rs, ui/mod.rs, ui/state.rs, ui/toolbar.rs, shortcuts.rs, assets/shell.css)

The screen for bringing in an old Python-era project (spec S16): choose the old project folder (the file
dialog starts in `~/.infamous-audio/projects`), choose where the new project goes, pick a sample rate,
import. The import itself is `Command::ImportLegacyProject` (Task 14): it opens the new project at once,
queues the audio files as ordinary import jobs and emits the report, which this screen shows after the
fact and which stays available from the status bar's "Import report" link until
dismissed. Nothing about the old project is ever modified (Task 22 tests that).

**Files:**
- Create: `apps/desktop/src/legacy.rs` (headless), `apps/desktop/src/ui/legacy.rs` (gui)
- Modify: `apps/desktop/src/{lib.rs,shortcuts.rs}`, `apps/desktop/src/ui/{mod.rs,toolbar.rs}`, `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: `Dialogs` (Task 28), `flows::{RATES, guard, PendingAction}` (Task 33), `AppModel.legacy_report`,
  `ImportReport`, `legacy_projects_dir` (Task 22).
- Produces (`infamous_desktop::legacy`):
  - `LegacyDraft { pub source: Option<PathBuf>, pub parent: Option<PathBuf>, pub rate_index: usize }` (`Default`: none, none, 1);
    `LegacyDraft::finish(&self) -> Result<Command, LegacyDraftError>` with
    `LegacyDraftError::{NoSource, NoFolder}`; `LegacyDraft::suggested_parent(&self, settings_dir: Option<&Path>, home: &Path) -> PathBuf`.
  - `ReportLine { pub carried: bool, pub text: String }`; `report_lines(report: &ImportReport) -> Vec<ReportLine>`
    (carried files first as `a.wav`, then each skipped item as `beats.json — tempo data is recreated by the tempo sub-project`);
    `report_summary(report: &ImportReport) -> String` (`"3 audio files imported, 7 items left behind"`, singular forms, `"nothing was left behind"` when none skipped).

- [ ] **Step 1: Write the failing tests**

`legacy.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::SkippedItem;
    use infamous_units::SampleRate;

    #[test]
    fn a_complete_draft_becomes_the_import_command() {
        let d = LegacyDraft { source: Some(PathBuf::from("/old/Song")), parent: Some(PathBuf::from("/new")), rate_index: 2 };
        assert_eq!(d.finish(), Ok(Command::ImportLegacyProject { source: PathBuf::from("/old/Song"), parent: PathBuf::from("/new"), sample_rate: SampleRate(96_000) }));
    }

    #[test]
    fn missing_choices_are_named() {
        assert_eq!(LegacyDraft::default().finish(), Err(LegacyDraftError::NoSource));
        let d = LegacyDraft { source: Some(PathBuf::from("/old")), ..LegacyDraft::default() };
        assert_eq!(d.finish(), Err(LegacyDraftError::NoFolder));
        assert!(LegacyDraftError::NoSource.to_string().contains("old project"));
    }

    #[test]
    fn the_destination_dialog_starts_in_the_projects_folder_or_home() {
        let d = LegacyDraft::default();
        assert_eq!(d.suggested_parent(Some(Path::new("/music")), Path::new("/home/me")), Path::new("/music"));
        assert_eq!(d.suggested_parent(None, Path::new("/home/me")), Path::new("/home/me"));
    }

    fn report(carried: &[&str], skipped: &[(&str, &str)]) -> ImportReport {
        ImportReport {
            carried: carried.iter().map(|s| (*s).to_owned()).collect(),
            skipped: skipped.iter().map(|(i, r)| SkippedItem { item: (*i).to_owned(), reason: (*r).to_owned() }).collect(),
        }
    }

    #[test]
    fn the_report_lists_what_came_along_and_what_stayed() {
        let lines = report_lines(&report(&["a.wav"], &[("beats.json", "later")]));
        assert_eq!(lines, vec![
            ReportLine { carried: true, text: "a.wav".into() },
            ReportLine { carried: false, text: "beats.json — later".into() },
        ]);
    }

    #[test]
    fn the_summary_counts_with_correct_plurals() {
        assert_eq!(report_summary(&report(&["a", "b", "c"], &[("x", "r"); 7])), "3 audio files imported, 7 items left behind");
        assert_eq!(report_summary(&report(&["a"], &[("x", "r")])), "1 audio file imported, 1 item left behind");
        assert_eq!(report_summary(&report(&[], &[])), "0 audio files imported, nothing was left behind");
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features legacy` (FAIL: compile).

- [ ] **Step 3: Implement**

```rust
//! The legacy import form and its report.

use std::path::{Path, PathBuf};

use infamous_application::{Command, ImportReport};
use infamous_units::SampleRate;

use crate::flows::RATES;

/// What is missing from the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LegacyDraftError {
    #[error("choose the old project folder")]
    NoSource,
    #[error("choose where the new project should be saved")]
    NoFolder,
}

/// The import form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyDraft {
    pub source: Option<PathBuf>,
    pub parent: Option<PathBuf>,
    pub rate_index: usize,
}

impl Default for LegacyDraft {
    fn default() -> Self { Self { source: None, parent: None, rate_index: 1 } }
}

impl LegacyDraft {
    /// The command, or what is missing.
    pub fn finish(&self) -> Result<Command, LegacyDraftError> {
        let source = self.source.clone().ok_or(LegacyDraftError::NoSource)?;
        let parent = self.parent.clone().ok_or(LegacyDraftError::NoFolder)?;
        let rate = RATES.get(self.rate_index).copied().unwrap_or(48_000);
        Ok(Command::ImportLegacyProject { source, parent, sample_rate: SampleRate(rate) })
    }

    /// Where the destination dialog starts.
    pub fn suggested_parent(&self, settings_dir: Option<&Path>, home: &Path) -> PathBuf {
        settings_dir.unwrap_or(home).to_path_buf()
    }
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportLine {
    pub carried: bool,
    pub text: String,
}

/// Carried items first, then the skipped ones with their reasons.
pub fn report_lines(report: &ImportReport) -> Vec<ReportLine> {
    report
        .carried
        .iter()
        .map(|c| ReportLine { carried: true, text: c.clone() })
        .chain(report.skipped.iter().map(|s| ReportLine { carried: false, text: format!("{} — {}", s.item, s.reason) }))
        .collect()
}

/// A one-sentence summary.
pub fn report_summary(report: &ImportReport) -> String {
    let n = report.carried.len();
    let files = if n == 1 { "1 audio file".to_owned() } else { format!("{n} audio files") };
    let left = match report.skipped.len() {
        0 => "nothing was left behind".to_owned(),
        1 => "1 item left behind".to_owned(),
        k => format!("{k} items left behind"),
    };
    format!("{files} imported, {left}")
}
```

Run: `cargo test -p infamous-desktop --no-default-features legacy` — Expected: 5 passed.

- [ ] **Step 4: The screen (gui)**

`ui/legacy.rs`: the `Screen::Legacy` panel with a `LegacyDraft` signal: "Choose old project…"
(`pick_folder("Old project", Some(&legacy_projects_dir(&home)))`), the chosen path, "Choose where to save
the new project…" (`pick_folder("New project location", Some(&draft.suggested_parent(...)))`), the rate
`Selector` (as in Task 33) and "Import". "Import" runs `guard(model, PendingAction::Legacy(cmd))`: dirty →
the unsaved panel, else send. Errors (scan failure: "… is not an infamous-audio project") appear in the
status line and the panel stays open. After success close the panel; the report is shown by a
`Screen::Report` panel opened when `model.legacy_report` is `Some` and the user clicks "Import report" in
the status bar (the link appears while it is `Some`; "Close" sets it to `None` via
`model_mut().legacy_report = None`): the summary on top, then `report_lines` as a scrolling list (carried
lines with class `ok`, skipped lines with class `dim`). Menu entry: toolbar overflow "Import old
project…" and `UiAction::OpenLegacyImport`.

- [ ] **Step 5: Smoke and walkthrough**

Smoke exit 0. By hand with a real Python-era project (or a copy of the test fixture): import → the new
project opens with stems "Preparing…" then ready; the report names `beats.json`, `warped/ (n files)` and
so on; the old folder is unchanged (`diff -r` against a backup copy is clean).

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): import old projects with a visible report of what was left behind"
```
