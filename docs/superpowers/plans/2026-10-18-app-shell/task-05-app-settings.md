# Task 5 — `AppSettings`

> Task 5 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** 3, 23 · **Shared files (append conflicts possible):** domain/src/lib.rs

The user's preferences as plain, validated data. The settings file (Task 18) and the settings screen
(Task 35) both go through this type. A value that is out of range never stops the app: `sanitized`
replaces it with the default and reports a warning (spec S10). Log settings are **not** here: they
already have `LogSettings` and `SetLogSettings`.

**Files:**
- Create: `crates/domain/src/settings.rs`
- Modify: `crates/domain/src/lib.rs`

**Interfaces:**
- Consumes: nothing.
- Produces (`infamous_domain`):
  - `ExportMode::{Loudness, Peak}`, `ExportFormat::{Float32, Pcm24}` (`Debug, Clone, Copy, PartialEq, Eq`).
  - `AudioSettings { pub buffer_frames: u32, pub device: Option<String> }`
  - `ExportSettings { pub mode: ExportMode, pub target_lufs: f64, pub ceiling_db: f64, pub format: ExportFormat }`
  - `PluginSettings { pub allow_third_party: bool }`, `UiSettings { pub light_theme: bool }`
  - `AppSettings { pub audio, pub export, pub plugins, pub ui, pub projects_dir: Option<PathBuf>, pub recent_projects: Vec<PathBuf> }` (`Default`, `Clone`, `PartialEq`); `projects_dir` must be absolute — a relative one is replaced by `None` with a warning
  - `AppSettings::BUFFER_CHOICES: [u32; 6]` = `[64, 128, 256, 512, 1024, 2048]`; `AppSettings::MAX_RECENT: usize = 10`
  - `AppSettings::sanitized(self) -> (AppSettings, Vec<SettingsWarning>)`
  - `AppSettings::note_recent(&mut self, PathBuf)` (moves to front, dedupes, truncates to `MAX_RECENT`)
  - `SettingsWarning { pub field: &'static str, pub message: String }`

- [ ] **Step 1: Write the failing tests**

Create `crates/domain/src/settings.rs` with this test module only; add `mod settings;` and
`pub use settings::{AppSettings, AudioSettings, ExportFormat, ExportMode, ExportSettings, PluginSettings, SettingsWarning, UiSettings};`
to `lib.rs` (the `pub use` line is wrapped by `rustfmt`; the `mod` and `pub use` lines sit in
alphabetical position among the existing ones).

The snippet below is `rustfmt`-clean as written. One test differs from the first draft of this
plan: `sanitizing_also_caps_and_dedupes_recent_projects` builds the settings with a struct update
expression instead of `let mut s = AppSettings::default(); s.recent_projects = …;`, because
`clippy::field_reassign_with_default` (denied by the workspace lints) fires on the assignment
form. The behaviour under test is unchanged.

`sanitizing_also_caps_and_dedupes_recent_projects` puts the duplicates *inside* the first
`MAX_RECENT` entries and asserts the exact expected list, so it fails for an implementation that
only caps and never dedupes, one that only removes *adjacent* duplicates, and one that keeps the
last instead of the first occurrence. The list is newest first, so the first occurrence of a path
wins.

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn defaults_are_the_v0_11_0_values() {
        let s = AppSettings::default();
        assert_eq!(s.audio.buffer_frames, 256);
        assert_eq!(s.audio.device, None);
        assert_eq!(s.export.mode, ExportMode::Loudness);
        assert_eq!(s.export.target_lufs, -23.0);
        assert_eq!(s.export.ceiling_db, -1.0);
        assert_eq!(s.export.format, ExportFormat::Float32);
        assert!(!s.plugins.allow_third_party);
        assert!(!s.ui.light_theme);
        assert!(s.recent_projects.is_empty());
    }

    #[test]
    fn valid_settings_pass_through_without_warnings() {
        let (s, warnings) = AppSettings::default().sanitized();
        assert_eq!(s, AppSettings::default());
        assert!(warnings.is_empty());
    }

    #[test]
    fn out_of_range_values_fall_back_with_a_warning_each() {
        let mut s = AppSettings::default();
        s.audio.buffer_frames = 300;
        s.export.target_lufs = -3.0;
        s.export.ceiling_db = f64::NAN;
        s.audio.device = Some(String::new());
        let (fixed, warnings) = s.sanitized();
        assert_eq!(fixed.audio.buffer_frames, 256);
        assert_eq!(fixed.export.target_lufs, -23.0);
        assert_eq!(fixed.export.ceiling_db, -1.0);
        assert_eq!(fixed.audio.device, None);
        let fields: Vec<_> = warnings.iter().map(|w| w.field).collect();
        assert_eq!(
            fields,
            [
                "audio.buffer_frames",
                "export.target_lufs",
                "export.ceiling_db",
                "audio.device"
            ]
        );
    }

    #[test]
    fn range_edges_are_accepted() {
        let mut s = AppSettings::default();
        s.export.target_lufs = -40.0;
        s.export.ceiling_db = 0.0;
        s.audio.buffer_frames = 2048;
        let (fixed, warnings) = s.sanitized();
        assert!(warnings.is_empty());
        assert_eq!(fixed.export.target_lufs, -40.0);
        assert_eq!(fixed.export.ceiling_db, 0.0);
    }

    #[test]
    fn recent_projects_are_deduped_newest_first_and_capped() {
        let mut s = AppSettings::default();
        for i in 0..12 {
            s.note_recent(PathBuf::from(format!("/p/{i}.infamous")));
        }
        s.note_recent(PathBuf::from("/p/5.infamous"));
        assert_eq!(s.recent_projects.len(), AppSettings::MAX_RECENT);
        assert_eq!(s.recent_projects[0], PathBuf::from("/p/5.infamous"));
        assert_eq!(
            s.recent_projects
                .iter()
                .filter(|p| p.ends_with("5.infamous"))
                .count(),
            1
        );
    }

    #[test]
    fn sanitizing_also_caps_and_dedupes_recent_projects() {
        // The duplicates sit inside the first MAX_RECENT entries, so an
        // implementation that only caps (and never dedupes) cannot pass.
        let s = AppSettings {
            recent_projects: [
                "/p/a.infamous",
                "/p/b.infamous",
                "/p/a.infamous",
                "/p/c.infamous",
                "/p/d.infamous",
                "/p/b.infamous",
                "/p/e.infamous",
                "/p/f.infamous",
                "/p/c.infamous",
                "/p/g.infamous",
                "/p/h.infamous",
                "/p/i.infamous",
                "/p/j.infamous",
                "/p/a.infamous",
            ]
            .map(PathBuf::from)
            .to_vec(),
            ..AppSettings::default()
        };
        let (fixed, _) = s.sanitized();
        // The list is newest first, so the first occurrence of a path wins.
        assert_eq!(
            fixed.recent_projects,
            [
                "/p/a.infamous",
                "/p/b.infamous",
                "/p/c.infamous",
                "/p/d.infamous",
                "/p/e.infamous",
                "/p/f.infamous",
                "/p/g.infamous",
                "/p/h.infamous",
                "/p/i.infamous",
                "/p/j.infamous",
            ]
            .map(PathBuf::from)
        );
        assert_eq!(fixed.recent_projects.len(), AppSettings::MAX_RECENT);
    }

    #[test]
    fn an_absolute_projects_dir_is_kept() {
        let s = AppSettings {
            projects_dir: Some(PathBuf::from("/music")),
            ..AppSettings::default()
        };
        let (fixed, warnings) = s.sanitized();
        assert_eq!(fixed.projects_dir, Some(PathBuf::from("/music")));
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_relative_projects_dir_falls_back_to_the_default_with_a_warning() {
        let s = AppSettings {
            projects_dir: Some(PathBuf::from("music/relative")),
            ..AppSettings::default()
        };
        let (fixed, warnings) = s.sanitized();
        assert_eq!(fixed.projects_dir, None);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].field, "projects_dir");
    }
}
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p infamous-domain settings::` — Expected: FAIL to compile (`AppSettings` not found).

- [ ] **Step 3: Implement**

```rust
//! User preferences: plain data, validated by [`AppSettings::sanitized`].

use std::path::PathBuf;

/// How an export is finalised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportMode {
    /// One static gain towards a loudness target, clamped to the ceiling.
    Loudness,
    /// One down-only static gain to the ceiling.
    Peak,
}

/// Sample format of an exported file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// 32-bit float WAV.
    Float32,
    /// 24-bit PCM WAV.
    Pcm24,
}

/// Audio device preferences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSettings {
    /// Device buffer size in frames; one of [`AppSettings::BUFFER_CHOICES`].
    pub buffer_frames: u32,
    /// Device name; `None` is the system default.
    pub device: Option<String>,
}

/// Export defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportSettings {
    /// Finalise mode.
    pub mode: ExportMode,
    /// Loudness target in LUFS, −40 … −6.
    pub target_lufs: f64,
    /// True-peak ceiling in dBFS, −12 … 0.
    pub ceiling_db: f64,
    /// File format.
    pub format: ExportFormat,
}

/// Plugin preferences.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PluginSettings {
    /// List and load third-party CLAP plugins (experimental, spec D12).
    pub allow_third_party: bool,
}

/// Look and feel.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiSettings {
    /// Light theme instead of the dark one.
    pub light_theme: bool,
}

/// One value that was replaced by its default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsWarning {
    /// Dotted name of the setting.
    pub field: &'static str,
    /// What was wrong.
    pub message: String,
}

/// All user preferences.
#[derive(Debug, Clone, PartialEq)]
pub struct AppSettings {
    /// Audio device.
    pub audio: AudioSettings,
    /// Export defaults.
    pub export: ExportSettings,
    /// Plugin handling.
    pub plugins: PluginSettings,
    /// Look and feel.
    pub ui: UiSettings,
    /// Where the New and Open dialogs start; `None` is the home directory.
    ///
    /// Must be an absolute path: a relative one is replaced by `None` with a
    /// warning, because the working directory of a GUI app is no place to
    /// start a file dialog.
    pub projects_dir: Option<PathBuf>,
    /// Recently opened project folders, newest first.
    pub recent_projects: Vec<PathBuf>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            audio: AudioSettings {
                buffer_frames: 256,
                device: None,
            },
            export: ExportSettings {
                mode: ExportMode::Loudness,
                target_lufs: -23.0,
                ceiling_db: -1.0,
                format: ExportFormat::Float32,
            },
            plugins: PluginSettings::default(),
            ui: UiSettings::default(),
            projects_dir: None,
            recent_projects: Vec::new(),
        }
    }
}

impl AppSettings {
    /// The buffer sizes the settings screen offers.
    pub const BUFFER_CHOICES: [u32; 6] = [64, 128, 256, 512, 1024, 2048];
    /// Most recent projects kept.
    pub const MAX_RECENT: usize = 10;

    /// Replaces every invalid value by its default and says which ones it replaced.
    pub fn sanitized(mut self) -> (Self, Vec<SettingsWarning>) {
        let defaults = Self::default();
        let mut warnings: Vec<SettingsWarning> = Vec::new();
        let mut warn = |field: &'static str, message: String| {
            warnings.push(SettingsWarning { field, message });
        };
        if !Self::BUFFER_CHOICES.contains(&self.audio.buffer_frames) {
            warn(
                "audio.buffer_frames",
                format!("{} is not an offered buffer size", self.audio.buffer_frames),
            );
            self.audio.buffer_frames = defaults.audio.buffer_frames;
        }
        if !(-40.0..=-6.0).contains(&self.export.target_lufs) {
            warn(
                "export.target_lufs",
                "must be between -40 and -6 LUFS".into(),
            );
            self.export.target_lufs = defaults.export.target_lufs;
        }
        if !(-12.0..=0.0).contains(&self.export.ceiling_db) {
            warn("export.ceiling_db", "must be between -12 and 0 dBFS".into());
            self.export.ceiling_db = defaults.export.ceiling_db;
        }
        if self.audio.device.as_deref() == Some("") {
            warn(
                "audio.device",
                "an empty device name means the system default".into(),
            );
            self.audio.device = None;
        }
        if matches!(self.projects_dir.as_ref(), Some(dir) if !dir.is_absolute()) {
            warn(
                "projects_dir",
                "must be an absolute path; the default is used instead".into(),
            );
            self.projects_dir = None;
        }
        let mut seen: Vec<PathBuf> = Vec::new();
        for path in std::mem::take(&mut self.recent_projects) {
            if !seen.contains(&path) && seen.len() < Self::MAX_RECENT {
                seen.push(path);
            }
        }
        self.recent_projects = seen;
        (self, warnings)
    }

    /// Puts `path` first in the recent list.
    pub fn note_recent(&mut self, path: PathBuf) {
        self.recent_projects.retain(|p| *p != path);
        self.recent_projects.insert(0, path);
        self.recent_projects.truncate(Self::MAX_RECENT);
    }
}
```

Note `(-40.0..=-6.0).contains(&NaN)` is false, so NaN falls back — the test relies on that.

`projects_dir` is rejected when it is relative: `sanitized` replaces it with the default (`None`,
the home directory) and warns under the field name `projects_dir`. A relative path would resolve
against the working directory of the app, which is arbitrary for a GUI program and differs between
a terminal launch and a desktop launcher; v0.11.0's Python settings validated the projects root as
absolute for the same reason. The warning keeps the user informed instead of silently changing
the folder the dialog starts in.

The ranges match v0.11.0's Python settings (`src/infamous_audio/ui/settings.py`:
`NORMALIZE_TARGET_RANGE = (-40.0, -6.0)`, `PEAK_CEILING_RANGE = (-12.0, 0.0)`, defaults
`−23.0 LUFS` / `−1.0 dBFS`); the app-shell spec does not restate them. The closure `warn` borrows
`warnings` mutably while `self` is borrowed mutably, but the two borrows are disjoint, so the
snippet compiles as written; the warnings come out in the order the test expects
(`audio.buffer_frames`, `export.target_lufs`, `export.ceiling_db`, `audio.device`).

- [ ] **Step 4: Run to verify it passes**

Run: `cargo test -p infamous-domain` — Expected: all pass.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/domain
git commit -m "feat(domain): add validated AppSettings"
```
