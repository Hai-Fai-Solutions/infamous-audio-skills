# Task 28 — The window shell: options, shortcuts, dialogs, toolbar and status bar

> Task 28 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first, then
> `api-inventory.md` (Task 0): it records the exact ui-kit and Vizia calls used below.
>
> **Depends on:** Task 27 · **Can run in parallel with:** none · **Shared files (append conflicts possible):** desktop hot spots (lib.rs, ui/mod.rs, ui/state.rs, ui/toolbar.rs, shortcuts.rs, assets/shell.css)

First window. It shows the toolbar, two empty regions where Tasks 29–31 add the transport, mixer and
rack, and the status bar; it runs the pump on a 30 Hz timer; it opens, saves and closes projects through
dialogs. The logic that decides *what happens* is headless and tested (options, keyboard shortcuts, the
close policy, the dialog abstraction); the Vizia code is thin and checked by the smoke test and a visual
review.

Feature split: `gui` (default) enables `dep:vizia`, `dep:rfd` and `infamous-ui-kit/gui`; everything in
this task above `ui/` is plain Rust and runs under `--no-default-features`.

**Files:**
- Create: `apps/desktop/src/{options.rs,shortcuts.rs,dialogs.rs,close_policy.rs}`,
  `apps/desktop/src/ui/{mod.rs,state.rs,toolbar.rs,statusbar.rs}`, `apps/desktop/assets/shell.css`,
  `apps/desktop/tests/css_contract.rs`
- Modify: `apps/desktop/Cargo.toml`, `apps/desktop/src/{lib.rs,main.rs}`, root `Cargo.toml` (workspace `vizia`, `rfd` entries already added by Tasks 1 and ui-kit Task 23)

**Interfaces:**
- Consumes: `Pump`, `AppModel`, `Runtime`, `Options` from bootstrap (Tasks 25–27); ui-kit `gui::{install, start_sync, column, row, panel, ThemeEvent}`.
- Produces (`infamous_desktop`):
  - `options::Cli` (clap `Parser`): `--light`, `--smoke-test` (close after 2 s), `--seconds N`, `--fake-audio`,
    `--data-dir <dir>`, `--allow-third-party`, `--project <path>`; `Cli::to_bootstrap(&self, os, home, xdg, exe_dir) -> bootstrap::Options`;
    `Cli::close_after(&self) -> Option<Duration>`.
  - `shortcuts::{Chord { code: KeyName, ctrl_or_cmd: bool, shift: bool }, KeyName, UiAction, action_for(chord: Chord, model: &AppModel) -> Option<UiAction>}`;
    `UiAction::{Run(Command), NewProject, OpenProject, ImportStems, ExportMix, OpenPlugins, OpenSettings, OpenLegacyImport}`.
  - `dialogs::Dialogs` trait: `pick_files(&self, title: &str, start: Option<&Path>) -> Vec<PathBuf>`,
    `pick_folder(&self, title: &str, start: Option<&Path>) -> Option<PathBuf>`,
    `save_file(&self, title: &str, suggested: &str, start: Option<&Path>) -> Option<PathBuf>`;
    `dialogs::FakeDialogs` (scripted answers, records questions), `dialogs::NativeDialogs` (gui feature, `rfd`).
  - `close_policy::{CloseDecision, decide(model: &AppModel) -> CloseDecision}` with
    `CloseDecision::{CloseNow, AskSaveOrDiscard, AskJobsRunning}`.
  - GUI (`ui`): `launch(runtime: Runtime, cli: &Cli) -> anyhow::Result<()>`, `ui::state::Ui` (shared handle:
    `send(&self, Command)`, `with_model(&self, FnOnce(&AppModel) -> T)`, `dialogs()`).

- [ ] **Step 1: Write the failing headless tests**

`options.rs` (tests only first):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use std::path::Path;
    use std::time::Duration;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(std::iter::once("infamous-audio-desktop").chain(args.iter().copied()))
            .unwrap()
    }

    #[test]
    fn no_arguments_means_real_audio_dark_theme_and_no_timeout() {
        let cli = parse(&[]);
        assert!(
            !cli.light && !cli.fake_audio && cli.close_after().is_none() && cli.project.is_none()
        );
    }

    #[test]
    fn smoke_test_closes_after_two_seconds_and_seconds_overrides() {
        assert_eq!(
            parse(&["--smoke-test"]).close_after(),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            parse(&["--seconds", "7"]).close_after(),
            Some(Duration::from_secs(7))
        );
        assert!(Cli::try_parse_from(["x", "--seconds", "soon"]).is_err());
    }

    #[test]
    fn data_dir_puts_every_path_below_it_and_the_flags_reach_the_bootstrap() {
        let cli = parse(&[
            "--data-dir",
            "/tmp/t",
            "--fake-audio",
            "--allow-third-party",
        ]);
        let options = cli.to_bootstrap(
            "linux",
            Path::new("/home/me"),
            &Default::default(),
            Path::new("/opt"),
        );
        assert!(options.fake_audio);
        assert_eq!(options.allow_third_party_override, Some(true));
        assert!(options.paths.settings_file.starts_with("/tmp/t"));
        let plain = parse(&[]).to_bootstrap(
            "linux",
            Path::new("/home/me"),
            &Default::default(),
            Path::new("/opt"),
        );
        assert_eq!(plain.allow_third_party_override, None);
        assert!(plain.paths.settings_file.starts_with("/home/me/.config"));
    }

    /// The explicit number wins over the smoke test's two seconds: the more specific
    /// request of the two.
    #[test]
    fn seconds_wins_over_the_smoke_test() {
        assert_eq!(
            parse(&["--smoke-test", "--seconds", "9"]).close_after(),
            Some(Duration::from_secs(9))
        );
    }
}
```

`shortcuts.rs` (tests only first):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::Event;

    fn ctrl(code: KeyName) -> Chord {
        Chord {
            code,
            ctrl_or_cmd: true,
            shift: false,
        }
    }
    fn plain(code: KeyName) -> Chord {
        Chord {
            code,
            ctrl_or_cmd: false,
            shift: false,
        }
    }

    #[test]
    fn space_toggles_play_and_pause_from_the_transport_state() {
        let mut m = AppModel::new(Default::default());
        assert_eq!(
            action_for(plain(KeyName::Space), &m),
            Some(UiAction::Run(Command::Play))
        );
        m.apply(&Event::Played);
        assert_eq!(
            action_for(plain(KeyName::Space), &m),
            Some(UiAction::Run(Command::Pause))
        );
    }

    #[test]
    fn undo_redo_and_save_use_the_platform_modifier() {
        let m = AppModel::new(Default::default());
        assert_eq!(
            action_for(ctrl(KeyName::Z), &m),
            Some(UiAction::Run(Command::Undo))
        );
        assert_eq!(
            action_for(
                Chord {
                    shift: true,
                    ..ctrl(KeyName::Z)
                },
                &m
            ),
            Some(UiAction::Run(Command::Redo))
        );
        assert_eq!(
            action_for(ctrl(KeyName::Y), &m),
            Some(UiAction::Run(Command::Redo))
        );
        assert_eq!(
            action_for(ctrl(KeyName::S), &m),
            Some(UiAction::Run(Command::SaveProject))
        );
        assert_eq!(
            action_for(ctrl(KeyName::O), &m),
            Some(UiAction::OpenProject)
        );
        assert_eq!(
            action_for(ctrl(KeyName::I), &m),
            Some(UiAction::ImportStems)
        );
        assert_eq!(action_for(ctrl(KeyName::N), &m), Some(UiAction::NewProject));
    }

    #[test]
    fn letters_without_the_modifier_and_unknown_chords_do_nothing() {
        let m = AppModel::new(Default::default());
        assert_eq!(action_for(plain(KeyName::Z), &m), None);
        assert_eq!(
            action_for(
                Chord {
                    shift: true,
                    ..plain(KeyName::Space)
                },
                &m
            ),
            None
        );
        assert_eq!(action_for(ctrl(KeyName::Space), &m), None);
    }

    /// The chords the window binds and nothing else.
    #[test]
    fn the_table_binds_exactly_the_documented_chords() {
        let m = AppModel::new(Default::default());
        let bound = [
            (KeyName::Space, false, false),
            (KeyName::Z, true, false),
            (KeyName::Z, true, true),
            (KeyName::Y, true, false),
            (KeyName::S, true, false),
            (KeyName::O, true, false),
            (KeyName::I, true, false),
            (KeyName::N, true, false),
            (KeyName::E, true, false),
        ];
        for code in [
            KeyName::Space,
            KeyName::Z,
            KeyName::Y,
            KeyName::S,
            KeyName::O,
            KeyName::I,
            KeyName::N,
            KeyName::E,
        ] {
            for ctrl_or_cmd in [false, true] {
                for shift in [false, true] {
                    let chord = Chord {
                        code,
                        ctrl_or_cmd,
                        shift,
                    };
                    assert_eq!(
                        action_for(chord, &m).is_some(),
                        bound.contains(&(code, ctrl_or_cmd, shift)),
                        "{code:?} ctrl={ctrl_or_cmd} shift={shift}"
                    );
                }
            }
        }
    }
}
```

`close_policy.rs` (tests only first):

```rust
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
```

`dialogs.rs` (tests only first):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_fake_returns_scripted_answers_in_order_and_records_the_questions() {
        let d = FakeDialogs::default();
        d.script_files(vec![PathBuf::from("/a.wav"), PathBuf::from("/b.wav")]);
        d.script_folder(Some(PathBuf::from("/projects")));
        d.script_save(None);
        assert_eq!(d.pick_files("Import", None).len(), 2);
        assert_eq!(
            d.pick_folder("Where?", Some(Path::new("/home"))),
            Some(PathBuf::from("/projects"))
        );
        assert_eq!(d.save_file("Export", "mix.wav", None), None);
        assert_eq!(
            d.questions(),
            [
                "pick_files: Import",
                "pick_folder: Where?",
                "save_file: Export (mix.wav)"
            ]
        );
        assert!(
            d.pick_files("Import", None).is_empty(),
            "no script left means the user cancelled"
        );
    }

    /// Every kind of question has its own script: a folder question never eats a file
    /// answer.
    #[test]
    fn the_scripts_of_the_kinds_do_not_mix() {
        let d = FakeDialogs::default();
        d.script_folder(Some(PathBuf::from("/only-folder")));
        assert!(d.pick_files("Import", None).is_empty());
        assert_eq!(
            d.pick_folder("Open", None),
            Some(PathBuf::from("/only-folder"))
        );
    }
}
```

- [ ] **Step 2: Run to verify they fail** — `cargo test -p infamous-desktop --no-default-features` (FAIL: compile).

- [ ] **Step 3: Implement the headless parts**

`options.rs`:

```rust
//! Command-line options.
//!
//! The options are parsed once, at the start of the process, and turned into the
//! composition root's [`Options`]. Everything that decides *where* the app keeps its
//! files is decided here, so the rest of the app never reads the environment.

use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Parser;

use crate::bootstrap::Options;
use crate::paths::{Paths, XdgDirs};

/// `infamous-audio-desktop` arguments.
#[derive(Parser, Debug, Clone, Default)]
#[command(
    name = "infamous-audio-desktop",
    version,
    about = "infamous-audio desktop app"
)]
pub struct Cli {
    /// Start in the light theme.
    #[arg(long)]
    pub light: bool,
    /// Close the window after two seconds (CI smoke test).
    #[arg(long)]
    pub smoke_test: bool,
    /// Close the window after this many seconds.
    #[arg(long)]
    pub seconds: Option<u64>,
    /// Use a silent fake audio device (CI, no sound card).
    #[arg(long)]
    pub fake_audio: bool,
    /// Keep every file (settings, logs, status) below this folder.
    #[arg(long)]
    pub data_dir: Option<PathBuf>,
    /// List and load third-party CLAP plugins (experimental).
    #[arg(long)]
    pub allow_third_party: bool,
    /// Open this project folder at start.
    #[arg(long)]
    pub project: Option<PathBuf>,
}

impl Cli {
    /// When to close the window by itself, if at all.
    ///
    /// `--seconds` wins over `--smoke-test`: the explicit number is the more specific
    /// request of the two.
    pub fn close_after(&self) -> Option<Duration> {
        self.seconds
            .map(Duration::from_secs)
            .or_else(|| self.smoke_test.then_some(Duration::from_secs(2)))
    }

    /// The composition-root options.
    ///
    /// `--data-dir` puts every file below one folder (what the tests and the CI smoke
    /// test use); without it the platform's own folders are used.
    pub fn to_bootstrap(&self, os: &str, home: &Path, xdg: &XdgDirs, exe_dir: &Path) -> Options {
        let paths = match &self.data_dir {
            Some(root) => Paths::under(root),
            None => Paths::for_os(os, home, xdg, exe_dir),
        };
        Options {
            paths,
            fake_audio: self.fake_audio,
            allow_third_party_override: self.allow_third_party.then_some(true),
        }
    }
}
```

(`XdgDirs` derives `Default` — it does in Task 25.) `shortcuts.rs`:

```rust
//! Keyboard shortcuts as pure data: which chord means which action.
//!
//! The table is plain data and the decision is a pure function of the chord and the
//! model, so the shortcuts are tested headless: no window, no Vizia, no event loop.

use infamous_application::Command;

use crate::model::AppModel;

/// The keys the app binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyName {
    /// The space bar.
    Space,
    /// Z.
    Z,
    /// Y.
    Y,
    /// S.
    S,
    /// O.
    O,
    /// I.
    I,
    /// N.
    N,
    /// E.
    E,
}

/// A key with its modifiers. `ctrl_or_cmd` is Ctrl on Linux and Cmd on macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    /// The key.
    pub code: KeyName,
    /// Whether the platform's "command" modifier is held.
    pub ctrl_or_cmd: bool,
    /// Whether shift is held.
    pub shift: bool,
}

/// What the UI should do. Commands go to the pump; the rest open dialogs or screens.
#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    /// Send the command to the application.
    Run(Command),
    /// Create a project.
    NewProject,
    /// Open a project folder.
    OpenProject,
    /// Import audio files into the open project.
    ImportStems,
    /// Render the mix to a file.
    ExportMix,
    /// Show the plugin list.
    OpenPlugins,
    /// Show the settings.
    OpenSettings,
    /// Import an old project.
    OpenLegacyImport,
}

/// The action for `chord`, if any.
///
/// The space bar is the only chord that depends on the model: it plays what is stopped
/// and pauses what is playing. Everything else is a fixed table.
pub fn action_for(chord: Chord, model: &AppModel) -> Option<UiAction> {
    match (chord.code, chord.ctrl_or_cmd, chord.shift) {
        (KeyName::Space, false, false) => Some(UiAction::Run(if model.transport.playing {
            Command::Pause
        } else {
            Command::Play
        })),
        (KeyName::Z, true, false) => Some(UiAction::Run(Command::Undo)),
        (KeyName::Z, true, true) | (KeyName::Y, true, false) => Some(UiAction::Run(Command::Redo)),
        (KeyName::S, true, false) => Some(UiAction::Run(Command::SaveProject)),
        (KeyName::O, true, false) => Some(UiAction::OpenProject),
        (KeyName::I, true, false) => Some(UiAction::ImportStems),
        (KeyName::N, true, false) => Some(UiAction::NewProject),
        (KeyName::E, true, false) => Some(UiAction::ExportMix),
        _ => None,
    }
}
```

`close_policy.rs`:

```rust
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
```

`dialogs.rs`:

```rust
//! File dialogs behind a trait, so the views can be tested with scripted answers.
//!
//! The trait is the only way the views reach the operating system's file chooser. The
//! headless build has the scripted [`FakeDialogs`]; the window build has the real
//! [`NativeDialogs`], which is the only part of this module that needs the `gui`
//! feature (and `rfd`).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// The questions the app asks the operating system.
pub trait Dialogs {
    /// Several files to open; empty when cancelled.
    fn pick_files(&self, title: &str, start: Option<&Path>) -> Vec<PathBuf>;
    /// One folder; `None` when cancelled.
    fn pick_folder(&self, title: &str, start: Option<&Path>) -> Option<PathBuf>;
    /// Where to save; `None` when cancelled.
    fn save_file(&self, title: &str, suggested: &str, start: Option<&Path>) -> Option<PathBuf>;
}

/// Scripted dialogs for tests: each question takes the next scripted answer, or "cancelled".
#[derive(Default)]
pub struct FakeDialogs {
    files: RefCell<VecDeque<Vec<PathBuf>>>,
    folders: RefCell<VecDeque<Option<PathBuf>>>,
    saves: RefCell<VecDeque<Option<PathBuf>>>,
    asked: RefCell<Vec<String>>,
}

impl FakeDialogs {
    /// The next `pick_files` returns `files`.
    pub fn script_files(&self, files: Vec<PathBuf>) {
        self.files.borrow_mut().push_back(files);
    }
    /// The next `pick_folder` returns `folder`.
    pub fn script_folder(&self, folder: Option<PathBuf>) {
        self.folders.borrow_mut().push_back(folder);
    }
    /// The next `save_file` returns `path`.
    pub fn script_save(&self, path: Option<PathBuf>) {
        self.saves.borrow_mut().push_back(path);
    }
    /// Every question asked so far.
    pub fn questions(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }
}

impl Dialogs for FakeDialogs {
    fn pick_files(&self, title: &str, _start: Option<&Path>) -> Vec<PathBuf> {
        self.asked.borrow_mut().push(format!("pick_files: {title}"));
        self.files.borrow_mut().pop_front().unwrap_or_default()
    }
    fn pick_folder(&self, title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.asked
            .borrow_mut()
            .push(format!("pick_folder: {title}"));
        self.folders.borrow_mut().pop_front().flatten()
    }
    fn save_file(&self, title: &str, suggested: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.asked
            .borrow_mut()
            .push(format!("save_file: {title} ({suggested})"));
        self.saves.borrow_mut().pop_front().flatten()
    }
}

/// The real file chooser of the platform.
///
/// The Linux backend is the XDG portal (`rfd`'s `xdg-portal` feature): no GTK, no extra
/// toolkit, and the dialog belongs to the desktop the user is sitting in front of.
#[cfg(feature = "gui")]
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeDialogs;

#[cfg(feature = "gui")]
impl NativeDialogs {
    /// The chooser of this platform.
    pub fn new() -> Self {
        Self
    }
}

/// The file types the import dialog offers.
#[cfg(feature = "gui")]
const AUDIO_TYPES: [&str; 9] = [
    "wav", "flac", "mp3", "ogg", "m4a", "aac", "aif", "aiff", "opus",
];

#[cfg(feature = "gui")]
impl Dialogs for NativeDialogs {
    fn pick_files(&self, title: &str, start: Option<&Path>) -> Vec<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("Audio", &AUDIO_TYPES);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_files().unwrap_or_default()
    }

    fn pick_folder(&self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_folder()
    }

    fn save_file(&self, title: &str, suggested: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(suggested);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.save_file()
    }
}
```

and, under `#[cfg(feature = "gui")]`, `NativeDialogs` over `rfd::FileDialog` (`add_filter("Audio",
&["wav","flac","mp3","ogg","m4a","aac","aif","aiff","opus"])`, `set_directory(start)`, `pick_files`,
`pick_folder`, `set_file_name(suggested).save_file()`). Run the headless tests: Expected: all pass.

- [ ] **Step 4: The GUI feature and the shell (checked by smoke test, not unit tests)**

`Cargo.toml`: `gui = ["dep:vizia", "dep:rfd", "infamous-ui-kit/gui"]`; add
`infamous-ui-kit = { workspace = true, default-features = false }` (the `gui` feature turns the views
on), `vizia = { workspace = true, optional = true }`, `rfd = { workspace = true, optional = true }`. Run
`cargo xtask arch-check` (an `apps/*` crate may depend on `ui-kit`).

`ui/state.rs` — the shared handle the views clone (single-threaded, `Rc`):

```rust
//! State shared by all views: the pump (commands + model), the dialogs and the signals.
//!
//! The views never touch the pump: they send a command through [`Ui`] and read the
//! model through the signals. The heartbeat (the window's 30 Hz ticker) writes the
//! model into the signals, so a view never has to know that a pump exists.

use std::cell::RefCell;
use std::rc::Rc;

use infamous_application::Command;
use vizia::prelude::Signal;

use crate::dialogs::Dialogs;
use crate::model::{AppModel, Severity};
use crate::pump::Pump;

/// Cloneable handle to the running app.
#[derive(Clone)]
pub struct Ui {
    pump: Rc<RefCell<Pump>>,
    dialogs: Rc<dyn Dialogs>,
}

impl Ui {
    /// A handle over the given pump and dialogs.
    ///
    /// The pump stays on the thread that built it: the engine's plugin instances belong
    /// to that thread for their whole life (spec S5).
    pub fn new(pump: Pump, dialogs: Rc<dyn Dialogs>) -> Self {
        Self {
            pump: Rc::new(RefCell::new(pump)),
            dialogs,
        }
    }

    /// Sends a command; errors become the status line. Returns whether it succeeded.
    pub fn send(&self, command: Command) -> bool {
        self.pump.borrow_mut().run(command)
    }

    /// Reads the model.
    pub fn with_model<T>(&self, read: impl FnOnce(&AppModel) -> T) -> T {
        read(self.pump.borrow().model())
    }

    /// One heartbeat.
    pub fn tick(&self) {
        self.pump.borrow_mut().tick();
    }

    /// File dialogs.
    pub fn dialogs(&self) -> &dyn Dialogs {
        &*self.dialogs
    }

    /// Puts a line in the status bar.
    pub fn set_status(&self, severity: Severity, text: impl Into<String>) {
        self.pump
            .borrow_mut()
            .model_mut()
            .set_status(severity, text.into());
    }

    /// Clears the status bar.
    pub fn dismiss_status(&self) {
        self.pump.borrow_mut().model_mut().dismiss_status();
    }
}

/// The parts of the model the views read through signals.
///
/// Every signal is written by the heartbeat and read by the views, so a view never
/// holds the model and never blocks on the pump.
#[derive(Clone, Copy)]
pub struct Signals {
    /// The status line's text.
    pub status: Signal<String>,
    /// Whether there is a status line at all.
    pub has_status: Signal<bool>,
    /// The status line's severity: `info`, `warning` or `error`.
    pub severity: Signal<String>,
    /// The running jobs, as one line of text.
    pub jobs: Signal<String>,
    /// The engine's load, as `dsp 12 %`.
    pub dsp: Signal<String>,
    /// The open project's name, with a `•` when it has unsaved changes.
    pub project: Signal<String>,
    /// Whether an undo would do something.
    pub can_undo: Signal<bool>,
    /// Whether a redo would do something.
    pub can_redo: Signal<bool>,
    /// Whether there is anything to save.
    pub can_save: Signal<bool>,
}

impl Signals {
    /// The signals of a window that has shown nothing yet.
    pub fn new() -> Self {
        Self {
            status: Signal::new(String::new()),
            has_status: Signal::new(false),
            severity: Signal::new("info".to_owned()),
            jobs: Signal::new(String::new()),
            dsp: Signal::new("dsp —".to_owned()),
            project: Signal::new(String::new()),
            can_undo: Signal::new(false),
            can_redo: Signal::new(false),
            can_save: Signal::new(false),
        }
    }
}

impl Default for Signals {
    fn default() -> Self {
        Self::new()
    }
}
```

`ui/mod.rs::launch` follows the gallery's `main` (Application::new closure; `gui::install(cx, theme,
None)`; `gui::start_sync(cx)`; the close timer for `--smoke-test`): build `Ui` and schedule a 33 ms
repeating heartbeat **through ui-kit's ticker, not a second Vizia timer** —
`gui::start_sync(cx)` has already started the window's only timer, and a second started timer makes
Vizia's `modify_timer` busy-loop the window at 100 % CPU. So use
`Ticker::every` (`cx.with_current(Entity::root(), |cx| { let mut cx = EventContext::new(cx);
Ticker::every(&mut cx, Duration::from_millis(33), move |cx| { ui.tick(); /* then push the model into
the signals */ }) })`), as the gallery's `arm_close` does (`apps/gallery/src/lib.rs:118-135`) — the
timer API Task 0 recorded — and register the keyboard handler: a root `View` whose `event` maps
`WindowEvent::KeyDown(code, _)` plus `cx.modifiers()` to a `Chord`, calls `action_for`, and executes the
`UiAction` (`Run(c)` → `ui.send(c)`; `NewProject`/`OpenProject`/`ImportStems`/`ExportMix` → Task 33's
flows; `OpenPlugins`/`OpenSettings`/`OpenLegacyImport` → screens of Tasks 32/34/35). The window title
follows the model: `<project name>[ *] — infamous-audio`. A close request goes through
`close_policy::decide`: `CloseNow` closes; the two asking decisions open the confirm panel of Task 33
(until then: close). On `--project`, send `Command::OpenProject` once after the first tick. On startup
show `runtime.startup_notices` (settings notice, warnings) as the first status line.

Layout (columns/rows from ui-kit): toolbar row (`ui/toolbar.rs`: buttons New, Open, Save, Import,
Export, Undo, Redo, Plugins, Settings — each a `Button::new(cx, |cx| Label::new(cx, "…")).on_press(…)`
sending the same `UiAction`s; Undo/Redo/Save disabled by `history`/`dirty` signals), then the transport
region (Task 29), the mixer region (Task 30) and the rack region (Task 31) as three `gui::panel`s that
contain a placeholder `Label` for now, then the status bar (`ui/statusbar.rs`: left the status line with
severity class `info`/`warning`/`error` and a dismiss button, middle the running jobs with their
progress, right `dsp NN %` and the project name with `•` when dirty). Add the CSS the shell needs to a
new `apps/desktop/assets/shell.css` that uses **only** ui-kit token variables (`var(--ui-...)`); load it
with `cx.add_stylesheet` after `install`. Colour literals are forbidden there (ui-kit contract U13) —
add a test `tests/css_contract.rs` that fails if `shell.css` contains `#` followed by hex digits or
`rgb(`.

**What the real Vizia forced (the plan above was wrong about these):**

- **A button cannot hold the app.** Vizia 0.4.0's `on_press` takes
  `F: 'static + Fn(&mut EventContext) + Send + Sync` (`crates/vizia_core/src/modifiers/actions.rs:346`),
  and the app's `Ui` holds an `Rc<RefCell<Pump>>`, which is neither `Send` nor `Sync`. The buttons
  therefore do not capture the `Ui`: they send a `ShellEvent::Action(action)` to the window, and the
  window's root model (which owns the `Ui`) carries the action out through `run_action`. The status
  bar's dismiss button sends `ShellEvent::DismissStatus` the same way. The root model is the pattern
  the Vizia example `examples/save_dialog.rs` uses.
- **`Event::map`'s closure cannot borrow the context** (it is `FnOnce(&M, &mut EventMeta)`), so the
  keyboard handler reads `cx.modifiers()` *before* it maps the event.
- **The window title is set with `cx.emit(WindowEvent::SetTitle(..))`**; the heartbeat only emits it
  when the title changed, so the window is not renamed 30 times a second.
- **`Application::run()` returns `Result<(), ApplicationError>`**, which `anyhow` takes.
- The stylesheet is compiled into the binary (`include_str!`) and added with `cx.add_stylesheet`, so
  the shell looks the same wherever the app is started from. The `gui` feature's `install` already
  puts the `ui-surface` class on the window root, so the composition root does not.

**The flows that belong to later tasks.** `OpenProject`, `ImportStems` and `ExportMix` use the
dialogs of this task and work now. `NewProject`, `OpenPlugins`, `OpenSettings` and `OpenLegacyImport`
belong to the project and plugin screens (Tasks 32–35); until they exist they say so in the status
line instead of doing nothing silently.

- [ ] **Step 5: Smoke test and visual check**

```bash
cargo build -p infamous-desktop
xvfb-run -a target/debug/infamous-audio-desktop --smoke-test --fake-audio --data-dir /tmp/ia-smoke
```

Expected: exit status 0 after about two seconds, no panic or error on stderr. Then look at it once with
a real display: `cargo run -p infamous-desktop -- --fake-audio --data-dir /tmp/ia-look` (and with
`--light`); the toolbar, the three placeholder panels and the status bar are visible, the window title is
`infamous-audio`, Ctrl+N opens the new-project flow once Task 33 exists (a no-op until then).

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop Cargo.toml Cargo.lock docs/superpowers/plans/2026-10-18-app-shell/task-28-window-shell.md
git commit -m "feat(desktop): window shell with toolbar, status bar, shortcuts and dialogs"
```
