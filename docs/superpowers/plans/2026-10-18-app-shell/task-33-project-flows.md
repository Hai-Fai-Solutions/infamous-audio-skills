# Task 33 — Project flows: new, open, recents, recovery, import, export, unsaved changes

> Task 33 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) and
> [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** Task 28 · **Can run in parallel with:** 31, 36 · **Shared files (append conflicts possible):** desktop hot spots (lib.rs, ui/mod.rs, ui/state.rs, ui/toolbar.rs, shortcuts.rs, assets/shell.css); pump.rs

Everything that starts or ends a session of work, as small headless "flows" over the `Dialogs` trait
(Task 28) plus the panels that host them. The rules (spec failure table):

- **New** needs a valid project name (`ProjectName`, validated live with its error text), a parent folder
  and a sample rate (44.1 / 48 / 96 kHz, default 48). It refuses a target that already exists.
- **Open** takes a project folder; the recent list (from settings) opens with one click. If the project is
  locked by another instance the app offers "Open read-only".
- **Unsaved changes** always ask before New, Open, Legacy import and Quit: Save, Discard or Cancel.
- **Recovery:** after opening a project whose autosave is newer, a panel offers "Recover" or "Keep saved
  version".
- **Import** picks audio files (dialog or drag-and-drop) and sends one `ImportStems`; dropped files are
  batched (100 ms idle) so a drop of 20 files is one command.
- **Export** asks for a destination (`.wav` is appended when missing), uses the export defaults from the
  settings and sends `ExportMix`.
- Every successful open or create also sends `NoteRecentProject`.

**Files:**
- Create: `apps/desktop/src/flows.rs` (headless), `apps/desktop/src/ui/projects.rs` (gui)
- Modify: `apps/desktop/src/{lib.rs,pump.rs,controls.rs}`, `apps/desktop/src/ui/{mod.rs,state.rs}`,
  `apps/desktop/assets/shell.css`
- **Not modified:** `apps/desktop/src/ui/toolbar.rs` — the toolbar reads its enablement from
  `controls.rs`, so the rule change below reaches it without a change in the view.

**Interfaces:**
- Consumes: `Dialogs`/`FakeDialogs` (Task 28), `AppModel` (Task 26), `Command::{NewProject,OpenProject,OpenRecovered,SaveProject,CloseProject,ImportStems,ExportMix,NoteRecentProject}`,
  `ProjectName`, `ExportRequest`, `AppSettings`, `AppError`, `StorageError`.
- Produces (`infamous_desktop::flows`):
  - `RATES: [u32; 3] = [44_100, 48_000, 96_000]`.
  - `NewProjectDraft { pub name: String, pub parent: Option<PathBuf>, pub rate_index: usize }` (`Default`: empty name, no folder, index 1);
    `NewProjectDraft::name_error(&self) -> Option<String>`;
    `NewProjectDraft::finish(&self, exists: &dyn Fn(&Path) -> bool) -> Result<Command, DraftError>` with
    `DraftError::{BadName(String), NoFolder, TargetExists(PathBuf)}` (`Display` texts the panel shows).
  - `open_project_command(path: PathBuf, read_only: bool) -> Command`.
  - `PendingAction::{New(Command), Open(Command), Legacy(Command), Quit}`;
    `UnsavedChoice::{Save, Discard, Cancel}`;
    `unsaved_steps(choice: UnsavedChoice) -> Option<Vec<Command>>` (Save → `[SaveProject]`, Discard →
    `[CloseProject { discard_changes: true }]`, Cancel → `None`), and
    `guard(model: &AppModel, action: PendingAction) -> Guarded::{Proceed(PendingAction), Ask(PendingAction)}`
    (`Ask` exactly when the project is dirty).
  - `recent_projects(model: &AppModel) -> Vec<PathBuf>` (settings order, entries whose folder still exists are *not* filtered here — the view greys missing ones via `exists`).
  - `import_command(files: Vec<PathBuf>) -> Option<Command>` (`None` when empty); `DropBatcher::{new(idle: Duration), push(path, now: Instant), take_ready(now: Instant) -> Option<Vec<PathBuf>>}`.
  - `export_command(model: &AppModel, chosen: PathBuf) -> Option<Command>` (`None` without a project; appends `.wav` when the extension is not `wav`, case-insensitive; defaults from `model.settings.export`);
    `suggested_export_name(model: &AppModel) -> String` (`<project name>.wav`, `mix.wav` without a project).
  - `Pump::last_error(&self) -> Option<&AppError>` (the most recent failed command's error, cleared by the next success).
  - `offers_read_only(error: &AppError) -> bool` (true for `AppError::Storage(StorageError::Locked { .. })`).

- [x] **Step 1: Write the failing tests**

`flows.rs`, tests only (the code as it stands — `cargo fmt` has been over it):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{AppError, Event, StorageError};
    use infamous_domain::{Project, ProjectName};
    use infamous_units::SampleRate;
    use std::time::{Duration, Instant};

    fn draft(name: &str, parent: Option<&str>) -> NewProjectDraft {
        NewProjectDraft {
            name: name.into(),
            parent: parent.map(PathBuf::from),
            rate_index: 1,
        }
    }

    fn never(_: &Path) -> bool {
        false
    }

    #[test]
    fn a_valid_draft_becomes_a_new_project_command() {
        let command = draft("My Song", Some("/music")).finish(&never).unwrap();
        assert_eq!(
            command,
            Command::NewProject {
                name: ProjectName::new("My Song").unwrap(),
                parent: PathBuf::from("/music"),
                sample_rate: SampleRate(48_000)
            }
        );
        let mut hi = draft("S", Some("/m"));
        hi.rate_index = 2;
        assert!(matches!(
            hi.finish(&never),
            Ok(Command::NewProject {
                sample_rate: SampleRate(96_000),
                ..
            })
        ));
    }

    #[test]
    fn problems_are_reported_in_words() {
        assert!(matches!(
            draft("", Some("/m")).finish(&never),
            Err(DraftError::BadName(_))
        ));
        assert!(matches!(
            draft("a/b", Some("/m")).finish(&never),
            Err(DraftError::BadName(_))
        ));
        assert_eq!(draft("S", None).finish(&never), Err(DraftError::NoFolder));
        assert_eq!(
            draft("S", Some("/m")).finish(&|p| p == Path::new("/m/S.infamous")),
            Err(DraftError::TargetExists(PathBuf::from("/m/S.infamous")))
        );
        assert!(draft("a/b", None).name_error().unwrap().contains('/'));
        assert_eq!(draft("fine name", None).name_error(), None);
        assert!(
            DraftError::TargetExists(PathBuf::from("/m/S.infamous"))
                .to_string()
                .contains("already exists")
        );
    }

    #[test]
    fn an_out_of_range_rate_index_falls_back_to_48k() {
        let mut d = draft("S", Some("/m"));
        d.rate_index = 99;
        assert!(matches!(
            d.finish(&never),
            Ok(Command::NewProject {
                sample_rate: SampleRate(48_000),
                ..
            })
        ));
    }

    fn dirty_model(dirty: bool) -> AppModel {
        let mut m = AppModel::new(Default::default());
        let p = Project::new(ProjectName::new("S").unwrap(), SampleRate(48_000));
        m.apply(&Event::ProjectOpened {
            project: Box::new(p),
            path: PathBuf::from("/m/S.infamous"),
            read_only: false,
        });
        m.apply(&Event::DirtyChanged(dirty));
        m
    }

    #[test]
    fn unsaved_work_is_asked_about_before_anything_replaces_it() {
        assert_eq!(
            guard(&dirty_model(true), PendingAction::Quit),
            Guarded::Ask(PendingAction::Quit)
        );
        assert_eq!(
            guard(&dirty_model(false), PendingAction::Quit),
            Guarded::Proceed(PendingAction::Quit)
        );
        assert_eq!(
            guard(&AppModel::new(Default::default()), PendingAction::Quit),
            Guarded::Proceed(PendingAction::Quit)
        );
    }

    #[test]
    fn the_three_answers_map_to_steps() {
        assert_eq!(
            unsaved_steps(UnsavedChoice::Save),
            Some(vec![Command::SaveProject])
        );
        assert_eq!(
            unsaved_steps(UnsavedChoice::Discard),
            Some(vec![Command::CloseProject {
                discard_changes: true
            }])
        );
        assert_eq!(unsaved_steps(UnsavedChoice::Cancel), None);
    }

    #[test]
    fn opening_read_only_is_offered_only_for_a_locked_project() {
        assert_eq!(
            open_project_command(PathBuf::from("/m/S.infamous"), true),
            Command::OpenProject {
                path: PathBuf::from("/m/S.infamous"),
                read_only: true
            }
        );
        assert!(offers_read_only(&AppError::Storage(StorageError::Locked {
            path: PathBuf::from("/m")
        })));
        assert!(!offers_read_only(&AppError::Storage(StorageError::NotFound {
            path: PathBuf::from("/m")
        })));
        assert!(!offers_read_only(&AppError::UnsavedChanges));
    }

    #[test]
    fn recents_come_from_the_settings_in_order() {
        let mut m = AppModel::new(Default::default());
        let s = infamous_domain::AppSettings {
            recent_projects: vec![PathBuf::from("/b.infamous"), PathBuf::from("/a.infamous")],
            ..Default::default()
        };
        m.apply(&Event::SettingsChanged {
            settings: Box::new(s),
            warnings: vec![],
        });
        assert_eq!(
            recent_projects(&m),
            [PathBuf::from("/b.infamous"), PathBuf::from("/a.infamous")]
        );
    }

    #[test]
    fn import_needs_files_and_drops_are_batched_until_idle() {
        assert_eq!(import_command(vec![]), None);
        assert_eq!(
            import_command(vec![PathBuf::from("/a.wav")]),
            Some(Command::ImportStems(vec![PathBuf::from("/a.wav")]))
        );
        let t0 = Instant::now();
        let mut b = DropBatcher::new(Duration::from_millis(100));
        b.push(PathBuf::from("/a.wav"), t0);
        b.push(PathBuf::from("/b.wav"), t0 + Duration::from_millis(60));
        assert_eq!(
            b.take_ready(t0 + Duration::from_millis(120)),
            None,
            "still within the idle window of the last drop"
        );
        assert_eq!(
            b.take_ready(t0 + Duration::from_millis(170)),
            Some(vec![PathBuf::from("/a.wav"), PathBuf::from("/b.wav")])
        );
        assert_eq!(
            b.take_ready(t0 + Duration::from_secs(5)),
            None,
            "a batch is delivered once"
        );
    }

    #[test]
    fn export_uses_the_settings_and_fixes_the_extension() {
        let mut m = dirty_model(false);
        let mut s = infamous_domain::AppSettings::default();
        s.export.mode = infamous_domain::ExportMode::Peak;
        s.export.format = infamous_domain::ExportFormat::Pcm24;
        m.apply(&Event::SettingsChanged {
            settings: Box::new(s),
            warnings: vec![],
        });
        match export_command(&m, PathBuf::from("/out/mix")).unwrap() {
            Command::ExportMix(r) => {
                assert_eq!(r.path, PathBuf::from("/out/mix.wav"));
                assert_eq!(r.mode, infamous_domain::ExportMode::Peak);
                assert_eq!(r.format, infamous_domain::ExportFormat::Pcm24);
                assert_eq!((r.target_lufs, r.ceiling_db), (-23.0, -1.0));
            }
            other => panic!("unexpected {other:?}"),
        }
        match export_command(&m, PathBuf::from("/out/MIX.WAV")).unwrap() {
            Command::ExportMix(r) => assert_eq!(r.path, PathBuf::from("/out/MIX.WAV")),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            export_command(&AppModel::new(Default::default()), PathBuf::from("/o/x.wav")),
            None
        );
        assert_eq!(suggested_export_name(&m), "S.wav");
        assert_eq!(suggested_export_name(&AppModel::new(Default::default())), "mix.wav");
    }
}
```

Pump test (add to `pump.rs` tests): after `p.run(Command::RemoveStem(StemId(9)))` fails,
`p.last_error()` is `Some(AppError::UnknownStem(_))`; after a later success it is `None`.

- [x] **Step 2: Run to verify they fail** — `cargo test -p infamous-desktop --no-default-features`
  (FAIL: 79 compile errors — every item of the interface above is missing).

- [x] **Step 3: Implement `flows.rs` and `Pump::last_error`**

```rust
//! Headless flows for projects, import and export.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use infamous_application::{AppError, Command, ExportRequest, StorageError};
use infamous_domain::ProjectName;
use infamous_units::SampleRate;

use crate::model::AppModel;

/// The sample rates the New dialog offers.
pub const RATES: [u32; 3] = [44_100, 48_000, 96_000];

/// Why a draft cannot become a project.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftError {
    /// The name is not a valid project name.
    #[error("{0}")]
    BadName(String),
    /// No folder was chosen for the project.
    #[error("choose a folder for the project")]
    NoFolder,
    /// Something is already there.
    #[error("{0:?} already exists; choose another name or folder")]
    TargetExists(PathBuf),
}

/// The New-project form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProjectDraft {
    /// The name the user typed.
    pub name: String,
    /// The folder the project folder is created in.
    pub parent: Option<PathBuf>,
    /// Which of [`RATES`] the project runs at.
    pub rate_index: usize,
}

impl Default for NewProjectDraft {
    fn default() -> Self {
        Self {
            name: String::new(),
            parent: None,
            rate_index: 1,
        }
    }
}

impl NewProjectDraft {
    /// The live message under the name field, if the name is not valid (empty is not an
    /// error yet).
    pub fn name_error(&self) -> Option<String> {
        if self.name.is_empty() {
            None
        } else {
            ProjectName::new(&self.name)
                .err()
                .map(|error| error.to_string())
        }
    }

    /// The command, or the first problem.
    pub fn finish(&self, exists: &dyn Fn(&Path) -> bool) -> Result<Command, DraftError> {
        let name =
            ProjectName::new(&self.name).map_err(|error| DraftError::BadName(error.to_string()))?;
        let parent = self.parent.clone().ok_or(DraftError::NoFolder)?;
        let target = parent.join(name.folder_name());
        if exists(&target) {
            return Err(DraftError::TargetExists(target));
        }
        let rate = RATES.get(self.rate_index).copied().unwrap_or(48_000);
        Ok(Command::NewProject {
            name,
            parent,
            sample_rate: SampleRate(rate),
        })
    }
}

/// `OpenProject`.
pub fn open_project_command(path: PathBuf, read_only: bool) -> Command {
    Command::OpenProject { path, read_only }
}

/// Whether a failed open should offer "open read-only".
pub fn offers_read_only(error: &AppError) -> bool {
    matches!(error, AppError::Storage(StorageError::Locked { .. }))
}

/// What the user wanted to do when unsaved changes got in the way.
#[derive(Debug, Clone, PartialEq)]
pub enum PendingAction {
    /// Create a project.
    New(Command),
    /// Open a project.
    Open(Command),
    /// Import an old project.
    Legacy(Command),
    /// Close the window.
    Quit,
}

/// The answer to "you have unsaved changes".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    /// Save the project first.
    Save,
    /// Throw the changes away.
    Discard,
    /// Stay where we are.
    Cancel,
}

/// The commands that clear the way, or `None` to stay where we are.
pub fn unsaved_steps(choice: UnsavedChoice) -> Option<Vec<Command>> {
    match choice {
        UnsavedChoice::Save => Some(vec![Command::SaveProject]),
        UnsavedChoice::Discard => Some(vec![Command::CloseProject {
            discard_changes: true,
        }]),
        UnsavedChoice::Cancel => None,
    }
}

/// Whether to run `action` or ask first.
#[derive(Debug, Clone, PartialEq)]
pub enum Guarded {
    /// Nothing would be lost: go ahead.
    Proceed(PendingAction),
    /// The project has unsaved changes: ask first.
    Ask(PendingAction),
}

/// `Ask` exactly when the open project has unsaved changes.
///
/// This is the same rule the close policy uses ([`crate::close_policy`]): a project with
/// unsaved changes is worth more to the user than the action that would replace it.
pub fn guard(model: &AppModel, action: PendingAction) -> Guarded {
    if model.project.as_ref().is_some_and(|project| project.dirty) {
        Guarded::Ask(action)
    } else {
        Guarded::Proceed(action)
    }
}

/// Recently opened projects, newest first.
pub fn recent_projects(model: &AppModel) -> Vec<PathBuf> {
    model.settings.recent_projects.clone()
}

/// `ImportStems`, or `None` when nothing was chosen.
pub fn import_command(files: Vec<PathBuf>) -> Option<Command> {
    (!files.is_empty()).then_some(Command::ImportStems(files))
}

/// Collects dropped files until no new one has arrived for `idle`.
///
/// A drop of twenty files is one command, not twenty: the window collects the files and
/// sends them when the drop is over.
#[derive(Debug)]
pub struct DropBatcher {
    /// How long the batch waits for another file.
    idle: Duration,
    /// The files of the batch so far.
    files: Vec<PathBuf>,
    /// When the last file arrived.
    last: Option<Instant>,
}

impl DropBatcher {
    /// A batcher that waits `idle` after the last file.
    pub fn new(idle: Duration) -> Self {
        Self {
            idle,
            files: Vec::new(),
            last: None,
        }
    }

    /// Adds a file to the batch.
    pub fn push(&mut self, path: PathBuf, now: Instant) {
        self.files.push(path);
        self.last = Some(now);
    }

    /// The batch, when no new file arrived for `idle`.
    pub fn take_ready(&mut self, now: Instant) -> Option<Vec<PathBuf>> {
        let last = self.last?;
        if now.duration_since(last) >= self.idle {
            self.last = None;
            Some(std::mem::take(&mut self.files))
        } else {
            None
        }
    }
}

/// `<project>.wav`.
pub fn suggested_export_name(model: &AppModel) -> String {
    model.project.as_ref().map_or_else(
        || "mix.wav".to_owned(),
        |project| format!("{}.wav", project.name),
    )
}

/// `ExportMix` for `chosen`, with the export defaults from the settings.
pub fn export_command(model: &AppModel, chosen: PathBuf) -> Option<Command> {
    model.project.as_ref()?;
    let is_wav = chosen
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"));
    let path = if is_wav {
        chosen
    } else {
        let mut name = chosen.into_os_string();
        name.push(".wav");
        PathBuf::from(name)
    };
    let export = &model.settings.export;
    Some(Command::ExportMix(Box::new(ExportRequest {
        path,
        format: export.format,
        mode: export.mode,
        target_lufs: export.target_lufs,
        ceiling_db: export.ceiling_db,
    })))
}
```

(Add `thiserror` to the desktop crate's dependencies.) `Pump`: field `last_error: Option<AppError>`
set in `run_with_events` on `Err` and cleared on `Ok`; accessor `last_error(&self)`.

Run: `cargo test -p infamous-desktop --no-default-features` — Expected: all pass.

- [x] **Step 4: The panels and wiring (gui)**

`ui/projects.rs` provides the modal panels selected by `Screen`:

- **NewProject:** Vizia `Textbox` bound to `draft.name` (a `Signal<String>`) with the live `name_error`
  label (class `error`) beneath; a "Choose folder…" button (`dialogs().pick_folder("Project location",
  settings.projects_dir)`) and the chosen path label; a `Selector` over `ParamMeta::choice("rate", "Sample
  rate", ["44.1 kHz", "48 kHz", "96 kHz"], 1)` backed by a tiny `ParamBinding` over `draft.rate_index`;
  "Create" runs `draft.finish(&|p| p.exists())` → on `Ok(cmd)` `ui.send(cmd)` then `NoteRecentProject`; on
  `Err` show the message; "Cancel".
- **OpenProject:** "Choose folder…" (`pick_folder`) and the recents list (`recent_projects(model)`; entries
  whose folder is missing are shown dim and not clickable). Choosing sends `open_project_command(path,
  false)` through `guard`; if it fails and `offers_read_only(pump.last_error())`, show "This project is
  open in another instance. [Open read-only] [Cancel]".
- **ConfirmUnsaved:** three buttons → `unsaved_steps(choice)`; run the steps, then the stored
  `PendingAction` (New → open the New panel, Open → open the Open panel, Legacy → the Task 34 panel, Quit →
  close the window for real). `Cancel` clears the pending action.
- **Recovery:** shown when `model.take_recovery_offer()` returns a path: "Unsaved work from a previous
  session was found. [Recover] [Keep saved version]" → `Command::OpenRecovered { path }` (after which
  `guard` is not needed: the project was just opened clean) or dismiss.
- **Import:** the toolbar/`Ctrl+I` handler calls `dialogs().pick_files("Import audio", None)` →
  `import_command(files)`; the window's drop handler pushes into a `DropBatcher` and the 30 Hz timer
  calls `take_ready(now)` → `import_command`. **Export:** `save_file("Export mix", &suggested_export_name,
  exports dir)` → `export_command` → send. Wire the close request to `close_policy::decide`/`guard`.

Every send that returns `true` for New/Open also sends `Command::NoteRecentProject(path)`: the path comes
from the `ProjectOpened` event — handle it centrally in `Ui::send` by inspecting the returned events
(`Pump::run_with_events`) so no panel repeats it.

**What the code does (the plan above, as built):**

- The **draft lives in the signals** (`draft_name`, `draft_parent`, `draft_rate`), not in the model: the
  panel writes them, the window reads them when the project is created. The `Textbox` reports every edit
  as `ShellEvent::DraftName(text)`; the heartbeat writes the live `name_error` into a signal, so the
  message under the field follows the typing.
- The **sample rate** is the ui-kit's `Selector` over a small `ParamBinding` (`RateBinding` in
  `ui/projects.rs`) that reads and writes the `draft_rate` signal: the normalised value of option `i` is
  `i / (len - 1)`, exactly what the ui-kit expects.
- The **guard** is applied to the *command*, not to the panel: opening the New or the Open panel loses
  nothing, so the question is asked when the project would really be created or opened (`Create`, the
  folder chooser, a recent entry). `guard` is the same rule as `close_policy::decide` — the project is
  dirty → ask.
- The **close request** is wired to the policy: `WindowEvent::WindowClose` is *consumed* when the policy
  says "ask", and the `ConfirmUnsaved` panel carries `PendingAction::Quit`. After the answer's steps ran,
  the root model emits `WindowEvent::WindowClose` again — the project is saved or closed by then, so the
  policy lets the window go. The `AskJobsRunning` decision keeps the window open and says so in the
  status line (there is no jobs panel in this task).
- **`NoteRecentProject`** is sent by `Ui::send`: it runs the command with `Pump::run_with_events` and
  sends `Command::NoteRecentProject(path)` for every `Event::ProjectOpened` the command produced.
- **Drag and drop** is `WindowEvent::Drop(DropData::File(path))` on the root model; the file goes into the
  `DropBatcher` (100 ms idle) and the 30 Hz ticker takes the ready batch and sends one `ImportStems`.
- The **export** uses `suggested_export_name(model)` as the name the file chooser suggests and the
  project's own `exports/` folder as its start folder; `export_command` appends `.wav` and takes the
  format, the mode and the loudness defaults from `model.settings.export`.
- The **Legacy import** is Task 34's panel: the guard is in place and routes to `Screen::Legacy`, which
  shows a placeholder until then.
- `controls.rs`: **New and Open are always enabled** now. They were dimmed while the project was dirty
  ("the session refuses both"), but the session's refusal is the backstop — the guard asks the user
  first, so the button may always be pressed. Without this the mouse and the keyboard would behave
  differently.

- [x] **Step 5: Smoke and walkthrough**

Smoke exit 0 (`cargo run -p infamous-desktop -- --seconds 4 --fake-audio --data-dir …`). The New and
the Open panels were rendered on a Wayland session and look right (name field with its live message,
the folder chooser, the three rates with 48 kHz chosen, the recent list, the three buttons of the
confirmation). The click-through (creating a project, the drag and drop, the recovery after a crash) was
**not** done by hand: the session has no way to send pointer or key events to the window (no pointer
injection tool, and the virtual keyboard does not reach the window), so those paths are covered by the
headless tests and by the code, not by a click.

- [x] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): new, open, recents, recovery, import, export and unsaved-changes flows"
```

## What the plan got wrong (fixed in the same commit)

1. `AppSettings` may not be built by assigning a field to `Default::default()` — clippy's
   `field_reassign_with_default` denies it. The recents test builds the struct literally.
2. The **New panel is opened before the name is known**, so the guard cannot sit in front of the panel
   itself: it sits in front of the command the panel produces (`Command::NewProject`). The same holds for
   Open.
3. The plan's file list names `ui/toolbar.rs`; the toolbar needed no change, because the enablement comes
   from `controls.rs` — which had to change (New and Open are always enabled now).
4. `ui/projects.rs` needs the ui-kit's `Selector`, which needs a `ParamBinding`; the plan mentioned "a
   tiny `ParamBinding`" without saying where it lives. It lives in `ui/projects.rs` (it is a view
   concern) and writes the draft's rate index in a signal.
