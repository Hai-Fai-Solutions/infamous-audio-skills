# Task 19 — `adapters/settings`: `settings.toml`

> Task 19 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 10 · **Can run in parallel with:** 11, 18, 24 · **Shared files (append conflicts possible):** root Cargo.toml

`FileSettings` implements `SettingsRepository` (Task 10) on a TOML file and provides the startup
`load()`. Spec S10 and Review Focus 7: a hand-edited or damaged file never stops the app from starting.

- **Missing file** → defaults, no warning.
- **Parse error** → the file is moved to `settings.toml.corrupt-<unix seconds>` (never deleted),
  defaults are used and a notice says where the old file went.
- **Wrong type or invalid value** in one key → that key takes its default and a warning names it; the
  other keys are kept.
- **Unknown keys** are ignored on load and **preserved** on save (the save merges into the file that is
  on disk).

File shape:

```toml
[audio]
buffer_frames = 256
device = "Built-in Output"      # absent = system default
[export]
mode = "loudness"               # or "peak"
target_lufs = -23.0
ceiling_db = -1.0
format = "float32"              # or "pcm24"
[plugins]
allow_third_party = false
[ui]
light_theme = false
[projects]
dir = "/home/me/Music"          # absent = home directory
recent = ["/home/me/Music/Song.infamous"]
```

**Files:**
- Create: `crates/adapters/settings/Cargo.toml`, `src/lib.rs`, `src/mapping.rs`, `src/file.rs`
- Modify: root `Cargo.toml` (member + `infamous-adapter-settings` workspace dep)

**Interfaces:**
- Consumes: `AppSettings` & friends (Task 5), `SettingsRepository`, `PortError` (Task 10), `toml` (Task 1).
- Produces (`infamous_adapter_settings`):
  - `FileSettings::new(path: PathBuf) -> Self`; `impl SettingsRepository for FileSettings`.
  - `FileSettings::load(&self) -> LoadedSettings`; `LoadedSettings { pub settings: AppSettings, pub warnings: Vec<SettingsWarning>, pub notice: Option<String> }`.
  - `default_settings_path(os: &str, home: &Path, xdg_config_home: Option<&Path>) -> Result<PathBuf, UnsupportedPlatform>`;
    `UnsupportedPlatform(pub String)` (an operating system without a settings folder).

- [ ] **Step 1: Crate skeleton**

`Cargo.toml` (the storage adapter of Task 18 lives in the same round, so this mirrors the other
adapters — the audio-files one is the model):

```toml
[package]
name = "infamous-adapter-settings"
description = "settings.toml for infamous-audio."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-application.workspace = true
infamous-domain.workspace = true
toml.workspace = true
tracing.workspace = true
thiserror.workspace = true

[dev-dependencies]
tempfile.workspace = true

[lints]
workspace = true
```

The adapter reports a failed write as `PortError`, which the application owns; `thiserror` is used for
the one error type the adapter owns itself, `UnsupportedPlatform`.
Register the member and the workspace dependency (`infamous-adapter-settings = { path =
"crates/adapters/settings" }`) in the root `Cargo.toml`. The file modules are `mapping` (pure
`Table` ⇄ `AppSettings`) and `file` (I/O).

`src/lib.rs`:

```rust
//! Settings adapter: the `settings.toml` file the app reads at startup and writes on change.
//!
//! A hand-edited or damaged file never stops the app from starting: a missing file gives the
//! defaults, a file that cannot be parsed is moved aside (never deleted) and a value of the wrong
//! type falls back to its default with a warning that names it.

mod file;
mod mapping;

pub use file::{FileSettings, LoadedSettings, UnsupportedPlatform, default_settings_path};
```

- [ ] **Step 2: Write the failing mapping tests**

`src/mapping.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn parse(text: &str) -> toml::Table {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn an_empty_table_is_the_defaults_without_warnings() {
        let (s, w) = read(&parse(""));
        assert_eq!(s, AppSettings::default());
        assert!(w.is_empty());
    }

    #[test]
    fn every_known_key_is_read() {
        let (s, w) = read(&parse(
            r#"
            [audio]
            buffer_frames = 512
            device = "USB"
            [export]
            mode = "peak"
            target_lufs = -16.0
            ceiling_db = -2.0
            format = "pcm24"
            [plugins]
            allow_third_party = true
            [ui]
            light_theme = true
            [projects]
            dir = "/music"
            recent = ["/music/a.infamous", "/music/b.infamous"]
            "#,
        ));
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(s.audio.buffer_frames, 512);
        assert_eq!(s.audio.device.as_deref(), Some("USB"));
        assert_eq!(s.export.mode, ExportMode::Peak);
        assert_eq!(s.export.format, ExportFormat::Pcm24);
        assert_eq!(s.export.target_lufs, -16.0);
        assert!(s.plugins.allow_third_party && s.ui.light_theme);
        assert_eq!(s.projects_dir, Some(PathBuf::from("/music")));
        assert_eq!(s.recent_projects.len(), 2);
    }

    #[test]
    fn an_integer_where_a_float_is_expected_is_accepted() {
        let (s, w) = read(&parse("[export]\ntarget_lufs = -20\n"));
        assert!(w.is_empty());
        assert_eq!(s.export.target_lufs, -20.0);
    }

    #[test]
    fn a_wrong_type_or_unknown_name_falls_back_with_a_warning_per_key() {
        let (s, w) = read(&parse(
            r#"
            [audio]
            buffer_frames = "big"
            [export]
            mode = "loud"
            format = 3
            [ui]
            light_theme = "yes"
            "#,
        ));
        let fields: Vec<_> = w.iter().map(|x| x.field).collect();
        assert_eq!(
            fields,
            [
                "audio.buffer_frames",
                "export.mode",
                "export.format",
                "ui.light_theme"
            ]
        );
        assert_eq!(s, AppSettings::default());
    }

    #[test]
    fn out_of_range_values_are_sanitised_by_the_domain_rules() {
        let (s, w) = read(&parse("[audio]\nbuffer_frames = 300\n"));
        assert_eq!(s.audio.buffer_frames, 256);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn writing_then_reading_round_trips_and_keeps_unknown_keys() {
        let mut settings = AppSettings::default();
        settings.audio.device = Some("USB".into());
        settings.export.mode = ExportMode::Peak;
        settings.recent_projects = vec![PathBuf::from("/a.infamous")];
        let mut table = parse("[future]\nthing = 1\n[audio]\nunknown_audio_key = true\n");
        write(&mut table, &settings);
        assert_eq!(table["future"]["thing"].as_integer(), Some(1));
        assert_eq!(table["audio"]["unknown_audio_key"].as_bool(), Some(true));
        let (back, w) = read(&table);
        assert!(w.is_empty());
        assert_eq!(back, settings);
    }

    #[test]
    fn a_cleared_device_and_directory_disappear_from_the_file() {
        let mut table = parse("[audio]\ndevice = \"USB\"\n[projects]\ndir = \"/x\"\n");
        write(&mut table, &AppSettings::default());
        assert!(table["audio"].as_table().unwrap().get("device").is_none());
        assert!(table["projects"].as_table().unwrap().get("dir").is_none());
    }
}
```

- [ ] **Step 3: Run to verify they fail** — `cargo test -p infamous-adapter-settings mapping` (FAIL: compile).

- [ ] **Step 4: Implement `mapping.rs`**

```rust
//! Pure mapping between a TOML table and [`AppSettings`].
//!
//! The mapping never fails: a key of the wrong type falls back to its default and produces a
//! warning that names it, and the values the domain rejects are sanitized by
//! [`AppSettings::sanitized`]. Keys the file has and this version does not know are ignored.

use std::path::PathBuf;

use infamous_domain::{AppSettings, ExportFormat, ExportMode, SettingsWarning};
use toml::{Table, Value};

/// The named section of the file, if it is one.
fn section<'a>(table: &'a Table, name: &str) -> Option<&'a Table> {
    table.get(name).and_then(Value::as_table)
}

/// Reads a typed key; a present key of the wrong type produces a warning and `None`.
fn pick<T>(
    table: Option<&Table>,
    field: &'static str,
    key: &str,
    warnings: &mut Vec<SettingsWarning>,
    convert: impl Fn(&Value) -> Option<T>,
) -> Option<T> {
    let value = table?.get(key)?;
    match convert(value) {
        Some(v) => Some(v),
        None => {
            warnings.push(SettingsWarning {
                field,
                message: format!("{value} is not valid here; using the default"),
            });
            None
        }
    }
}

/// A number, written as a float or as an integer.
fn float(value: &Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|i| i as f64))
}

/// Reads the settings and sanitizes them. Returns every warning, in field order.
pub(crate) fn read(table: &Table) -> (AppSettings, Vec<SettingsWarning>) {
    let mut warnings: Vec<SettingsWarning> = Vec::new();
    let mut settings = AppSettings::default();

    let audio = section(table, "audio");
    if let Some(value) = pick(
        audio,
        "audio.buffer_frames",
        "buffer_frames",
        &mut warnings,
        |v| v.as_integer().and_then(|i| u32::try_from(i).ok()),
    ) {
        settings.audio.buffer_frames = value;
    }
    if let Some(value) = pick(audio, "audio.device", "device", &mut warnings, |v| {
        v.as_str().map(str::to_owned)
    }) {
        settings.audio.device = Some(value);
    }

    let export = section(table, "export");
    if let Some(value) = pick(export, "export.mode", "mode", &mut warnings, |v| {
        match v.as_str()? {
            "loudness" => Some(ExportMode::Loudness),
            "peak" => Some(ExportMode::Peak),
            _ => None,
        }
    }) {
        settings.export.mode = value;
    }
    if let Some(value) = pick(
        export,
        "export.target_lufs",
        "target_lufs",
        &mut warnings,
        float,
    ) {
        settings.export.target_lufs = value;
    }
    if let Some(value) = pick(
        export,
        "export.ceiling_db",
        "ceiling_db",
        &mut warnings,
        float,
    ) {
        settings.export.ceiling_db = value;
    }
    if let Some(value) = pick(
        export,
        "export.format",
        "format",
        &mut warnings,
        |v| match v.as_str()? {
            "float32" => Some(ExportFormat::Float32),
            "pcm24" => Some(ExportFormat::Pcm24),
            _ => None,
        },
    ) {
        settings.export.format = value;
    }

    if let Some(value) = pick(
        section(table, "plugins"),
        "plugins.allow_third_party",
        "allow_third_party",
        &mut warnings,
        Value::as_bool,
    ) {
        settings.plugins.allow_third_party = value;
    }
    if let Some(value) = pick(
        section(table, "ui"),
        "ui.light_theme",
        "light_theme",
        &mut warnings,
        Value::as_bool,
    ) {
        settings.ui.light_theme = value;
    }

    let projects = section(table, "projects");
    if let Some(value) = pick(projects, "projects_dir", "dir", &mut warnings, |v| {
        v.as_str().map(PathBuf::from)
    }) {
        settings.projects_dir = Some(value);
    }
    if let Some(value) = pick(projects, "recent_projects", "recent", &mut warnings, |v| {
        v.as_array()?
            .iter()
            .map(|x| x.as_str().map(PathBuf::from))
            .collect::<Option<Vec<_>>>()
    }) {
        settings.recent_projects = value;
    }

    let (settings, mut domain_warnings) = settings.sanitized();
    warnings.append(&mut domain_warnings);
    (settings, warnings)
}

/// Applies `change` to the `name` section of the table, keeping the keys it does not know.
fn merge(table: &mut Table, name: &str, change: impl FnOnce(&mut Table)) {
    let mut section = match table.get(name) {
        Some(Value::Table(existing)) => existing.clone(),
        _ => Table::new(),
    };
    change(&mut section);
    table.insert(name.to_owned(), Value::Table(section));
}

/// Merges `settings` into `table`, leaving every key it does not know untouched.
pub(crate) fn write(table: &mut Table, settings: &AppSettings) {
    merge(table, "audio", |audio| {
        audio.insert(
            "buffer_frames".into(),
            Value::Integer(i64::from(settings.audio.buffer_frames)),
        );
        match &settings.audio.device {
            Some(device) => {
                audio.insert("device".into(), Value::String(device.clone()));
            }
            None => {
                audio.remove("device");
            }
        }
    });
    merge(table, "export", |export| {
        export.insert(
            "mode".into(),
            Value::String(match settings.export.mode {
                ExportMode::Loudness => "loudness".into(),
                ExportMode::Peak => "peak".into(),
            }),
        );
        export.insert(
            "target_lufs".into(),
            Value::Float(settings.export.target_lufs),
        );
        export.insert(
            "ceiling_db".into(),
            Value::Float(settings.export.ceiling_db),
        );
        export.insert(
            "format".into(),
            Value::String(match settings.export.format {
                ExportFormat::Float32 => "float32".into(),
                ExportFormat::Pcm24 => "pcm24".into(),
            }),
        );
    });
    merge(table, "plugins", |plugins| {
        plugins.insert(
            "allow_third_party".into(),
            Value::Boolean(settings.plugins.allow_third_party),
        );
    });
    merge(table, "ui", |ui| {
        ui.insert(
            "light_theme".into(),
            Value::Boolean(settings.ui.light_theme),
        );
    });
    merge(table, "projects", |projects| {
        match &settings.projects_dir {
            Some(dir) => {
                projects.insert(
                    "dir".into(),
                    Value::String(dir.to_string_lossy().into_owned()),
                );
            }
            None => {
                projects.remove("dir");
            }
        }
        projects.insert(
            "recent".into(),
            Value::Array(
                settings
                    .recent_projects
                    .iter()
                    .map(|path| Value::String(path.to_string_lossy().into_owned()))
                    .collect(),
            ),
        );
    });
}
```

(The `#[cfg(test)] mod tests` block of Step 2 lives at the end of the same file.)

The domain does the range checks: `read` hands the values it found to `AppSettings::sanitized`, which
replaces an invalid one by its default and names it. A wrong *type* is found here, before the domain
sees the value. The warning names are the domain's: `audio.buffer_frames`, `audio.device`,
`export.mode`, `export.target_lufs`, `export.ceiling_db`, `export.format`,
`plugins.allow_third_party`, `ui.light_theme`, `projects_dir` and `recent_projects` — the path of the
`AppSettings` field, so one setting always warns under the same name.

`write` merges into the table that is on disk, so a key this version does not know survives the save.
It copies the section it changes and puts it back, which keeps the unknown keys of that section and
needs no `unreachable!`.

Run: `cargo test -p infamous-adapter-settings mapping` — Expected: 7 passed.

- [ ] **Step 5: Write the failing file tests**

`src/file.rs`, tests only (`mod file; pub use file::{FileSettings, LoadedSettings, UnsupportedPlatform, default_settings_path};` in `lib.rs`):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_domain::ExportMode;
    use std::path::Path;

    fn settings_in(dir: &Path) -> FileSettings {
        FileSettings::new(dir.join("infamous-audio/settings.toml"))
    }

    #[test]
    fn a_missing_file_gives_defaults_without_a_notice() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = settings_in(dir.path()).load();
        assert_eq!(loaded.settings, AppSettings::default());
        assert!(loaded.warnings.is_empty() && loaded.notice.is_none());
    }

    #[test]
    fn save_creates_the_directory_and_load_reads_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let f = settings_in(dir.path());
        let mut s = AppSettings::default();
        s.export.mode = ExportMode::Peak;
        s.audio.buffer_frames = 1024;
        f.save(&s).unwrap();
        assert_eq!(f.load().settings, s);
    }

    #[test]
    fn saving_keeps_keys_this_version_does_not_know() {
        let dir = tempfile::tempdir().unwrap();
        let f = settings_in(dir.path());
        std::fs::create_dir_all(dir.path().join("infamous-audio")).unwrap();
        std::fs::write(f.path(), "[experimental]\nflag = true\n").unwrap();
        f.save(&AppSettings::default()).unwrap();
        let text = std::fs::read_to_string(f.path()).unwrap();
        assert!(
            text.contains("[experimental]") && text.contains("flag = true"),
            "{text}"
        );
    }

    #[test]
    fn a_corrupt_file_is_moved_aside_and_defaults_are_used() {
        let dir = tempfile::tempdir().unwrap();
        let f = settings_in(dir.path());
        std::fs::create_dir_all(dir.path().join("infamous-audio")).unwrap();
        std::fs::write(f.path(), "this is [not toml").unwrap();
        let loaded = f.load();
        assert_eq!(loaded.settings, AppSettings::default());
        let notice = loaded.notice.expect("a notice names the moved file");
        assert!(notice.contains("settings.toml.corrupt-"), "{notice}");
        assert!(!f.path().exists());
        let moved: Vec<_> = std::fs::read_dir(dir.path().join("infamous-audio"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            moved
                .iter()
                .any(|n| n.starts_with("settings.toml.corrupt-")),
            "{moved:?}"
        );
        // and saving works again afterwards
        f.save(&AppSettings::default()).unwrap();
    }

    #[test]
    fn a_save_never_overwrites_a_file_it_could_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let f = settings_in(dir.path());
        std::fs::create_dir_all(dir.path().join("infamous-audio")).unwrap();
        std::fs::write(f.path(), "this is [not toml").unwrap();
        f.save(&AppSettings::default()).unwrap();
        // The damaged file was moved aside, not overwritten.
        let moved: Vec<_> = std::fs::read_dir(dir.path().join("infamous-audio"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            moved
                .iter()
                .any(|n| n.starts_with("settings.toml.corrupt-")),
            "{moved:?}"
        );
        assert_eq!(f.load().settings, AppSettings::default());
    }

    #[test]
    fn invalid_values_in_a_good_file_become_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let f = settings_in(dir.path());
        std::fs::create_dir_all(dir.path().join("infamous-audio")).unwrap();
        std::fs::write(
            f.path(),
            "[audio]\nbuffer_frames = 7\n[ui]\nlight_theme = true\n",
        )
        .unwrap();
        let loaded = f.load();
        assert_eq!(loaded.warnings.len(), 1);
        assert!(loaded.settings.ui.light_theme);
        assert_eq!(loaded.settings.audio.buffer_frames, 256);
    }

    #[test]
    fn the_default_path_follows_the_platform_conventions() {
        let home = Path::new("/home/me");
        assert_eq!(
            default_settings_path("linux", home, None).unwrap(),
            Path::new("/home/me/.config/infamous-audio/settings.toml")
        );
        assert_eq!(
            default_settings_path("linux", home, Some(Path::new("/cfg"))).unwrap(),
            Path::new("/cfg/infamous-audio/settings.toml")
        );
        assert_eq!(
            default_settings_path("macos", home, Some(Path::new("/cfg"))).unwrap(),
            Path::new("/home/me/Library/Application Support/infamous-audio/settings.toml")
        );
    }

    #[test]
    fn a_relative_xdg_config_home_is_ignored() {
        let home = Path::new("/home/me");
        assert_eq!(
            default_settings_path("linux", home, Some(Path::new("relative"))).unwrap(),
            Path::new("/home/me/.config/infamous-audio/settings.toml")
        );
    }

    /// An operating system without a settings folder is an error, never Linux by default.
    #[test]
    fn an_unsupported_operating_system_is_an_error() {
        let error = default_settings_path("windows", Path::new("C:/Users/u"), None).unwrap_err();
        assert_eq!(error, UnsupportedPlatform("windows".to_owned()));
        assert!(error.to_string().contains("windows"), "{error}");
        assert!(
            error.to_string().contains("linux"),
            "the message lists what is supported"
        );
    }

    /// A directory is the user's own; it is never renamed away.
    #[test]
    fn a_directory_is_not_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::create_dir_all(&path).unwrap();
        let f = FileSettings::new(path.clone());
        let loaded = f.load();
        assert_eq!(loaded.settings, AppSettings::default());
        let notice = loaded.notice.expect("the directory is reported");
        assert!(notice.contains("not a regular file"), "{notice}");
        // The directory is untouched.
        assert!(path.is_dir());
        // And a save refuses instead of writing over it.
        assert!(f.save(&AppSettings::default()).is_err());
        assert!(path.is_dir());
    }

    /// A file name so long that the name a damaged file is moved to (`<name>.corrupt-<seconds>`)
    /// is longer than the file system allows, while the name a save writes through
    /// (`<name>.tmp-<pid>`) still fits: every candidate name of the move is refused, so the move
    /// cannot succeed — whatever the permissions of the directory are.
    fn a_name_the_move_cannot_use() -> String {
        format!("{}.toml", "x".repeat(235))
    }

    #[test]
    fn a_save_that_cannot_move_a_damaged_file_aside_fails_and_leaves_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let f = FileSettings::new(dir.path().join(a_name_the_move_cannot_use()));
        let damaged = "this is [not toml";
        std::fs::write(f.path(), damaged).unwrap();
        let error = f.save(&AppSettings::default()).unwrap_err();
        assert!(error.0.contains("could not be moved aside"), "{error}");
        // The damaged file is exactly as it was.
        assert_eq!(std::fs::read_to_string(f.path()).unwrap(), damaged);
    }
}

```

- [ ] **Step 6: Run to verify they fail** — `cargo test -p infamous-adapter-settings file` (FAIL: compile).

- [ ] **Step 7: Implement `file.rs`**

```rust
//! Reading and writing `settings.toml`.
//!
//! The file is written atomically (a temporary file in the same directory, then a rename) and is
//! never lost: a file that cannot be parsed is moved aside under a `settings.toml.corrupt-<time>`
//! name, so the user can still read what was in it.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use infamous_application::{PortError, SettingsRepository};
use infamous_domain::{AppSettings, SettingsWarning};
use toml::Table;

use crate::mapping::{read, write};

/// What `load` found.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedSettings {
    /// The effective, sanitized settings.
    pub settings: AppSettings,
    /// Values that were replaced by defaults.
    pub warnings: Vec<SettingsWarning>,
    /// A message for the user when the whole file had to be set aside.
    pub notice: Option<String>,
}

/// The settings file.
#[derive(Debug, Clone)]
pub struct FileSettings {
    path: PathBuf,
}

/// The operating system has no defined settings folder yet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "the settings folder is not defined for the operating system {0:?} (supported: linux, macos)"
)]
pub struct UnsupportedPlatform(pub String);

/// `<config dir>/infamous-audio/settings.toml` for the platform.
///
/// `os` is the value of [`std::env::consts::OS`]; `xdg_config_home` is `$XDG_CONFIG_HOME` on
/// Linux and is ignored when it is not an absolute path. An operating system that has no
/// settings folder yet is an error, never a guess (the same rule the plugin folders follow).
pub fn default_settings_path(
    os: &str,
    home: &Path,
    xdg_config_home: Option<&Path>,
) -> Result<PathBuf, UnsupportedPlatform> {
    match os {
        "macos" => Ok(home.join("Library/Application Support/infamous-audio/settings.toml")),
        "linux" => {
            let base = match xdg_config_home {
                Some(dir) if dir.is_absolute() => dir.to_path_buf(),
                _ => home.join(".config"),
            };
            Ok(base.join("infamous-audio/settings.toml"))
        }
        other => Err(UnsupportedPlatform(other.to_owned())),
    }
}

/// Writes `bytes` to `path` through a temporary file in the same directory.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut name = path
        .file_name()
        .map(std::ffi::OsString::from)
        .unwrap_or_default();
    name.push(format!(".tmp-{}", std::process::id()));
    let temp = path.with_file_name(name);
    let result = (|| {
        {
            let mut file = fs::File::create(&temp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

impl FileSettings {
    /// Settings stored at `path`.
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The file's location.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file's content as a table, or `None` when the file does not exist.
    fn read_table(&self) -> Result<Option<Table>, String> {
        match fs::read_to_string(&self.path) {
            Ok(text) => toml::from_str::<Table>(&text)
                .map(Some)
                .map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Moves the file aside so that it is never lost, and says where it went.
    ///
    /// Only a regular file is moved: a directory (or anything else) is left exactly as it is.
    fn move_aside(&self) -> Result<PathBuf, String> {
        let metadata = fs::metadata(&self.path).map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            return Err(format!("{} is not a regular file", self.path.display()));
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut aside = self.corrupt_name(stamp, 0);
        let mut counter = 1;
        while aside.exists() {
            aside = self.corrupt_name(stamp, counter);
            counter += 1;
        }
        fs::rename(&self.path, &aside).map_err(|e| e.to_string())?;
        Ok(aside)
    }

    /// The name a damaged file is moved to; `counter` keeps it apart from an older one.
    fn corrupt_name(&self, stamp: u64, counter: u32) -> PathBuf {
        let mut name = self
            .path
            .file_name()
            .map(std::ffi::OsString::from)
            .unwrap_or_default();
        if counter == 0 {
            name.push(format!(".corrupt-{stamp}"));
        } else {
            name.push(format!(".corrupt-{stamp}-{counter}"));
        }
        self.path.with_file_name(name)
    }

    /// Loads the settings; never fails (see the task description).
    pub fn load(&self) -> LoadedSettings {
        match self.read_table() {
            Ok(Some(table)) => {
                let (settings, warnings) = read(&table);
                LoadedSettings {
                    settings,
                    warnings,
                    notice: None,
                }
            }
            Ok(None) => LoadedSettings {
                settings: AppSettings::default(),
                warnings: Vec::new(),
                notice: None,
            },
            Err(reason) => {
                let notice = match self.move_aside() {
                    Ok(aside) => format!(
                        "settings.toml could not be read ({reason}); it was moved to {} and the defaults are used",
                        aside.display()
                    ),
                    Err(e) => format!(
                        "settings.toml could not be read ({reason}) and could not be moved aside ({e}); the defaults are used"
                    ),
                };
                tracing::warn!(notice = %notice, "the settings file could not be read");
                LoadedSettings {
                    settings: AppSettings::default(),
                    warnings: Vec::new(),
                    notice: Some(notice),
                }
            }
        }
    }
}

impl SettingsRepository for FileSettings {
    fn save(&self, settings: &AppSettings) -> Result<(), PortError> {
        let mut table = match self.read_table() {
            Ok(Some(table)) => table,
            Ok(None) => Table::new(),
            Err(reason) => {
                // A file that cannot be read is never overwritten: it is moved aside first.
                // When even that fails, the save fails and the file stays as it is.
                let aside = self.move_aside().map_err(|e| {
                    PortError(format!(
                        "{}: could not be read ({reason}) and could not be moved aside ({e}); the file was left untouched",
                        self.path.display()
                    ))
                })?;
                tracing::warn!(
                    reason = %reason,
                    aside = %aside.display(),
                    "the settings file could not be read and was moved aside"
                );
                Table::new()
            }
        };
        write(&mut table, settings);
        let text = toml::to_string(&table).map_err(|e| PortError(e.to_string()))?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| PortError(format!("{}: {e}", dir.display())))?;
        }
        write_atomic(&self.path, text.as_bytes())
            .map_err(|e| PortError(format!("{}: {e}", self.path.display())))
    }
}
```

- [ ] **Step 8: Run to verify they pass** — `cargo test -p infamous-adapter-settings` — Expected: 18 passed
(7 mapping tests and 11 file tests).

- [ ] **Step 9: Gate and commit**

```bash
mise run rs-check
git add -A Cargo.toml Cargo.lock crates/adapters/settings
git commit -m "feat(settings): settings.toml that survives hand edits and damage"
```

## What changed while the task was implemented

1. **The warning names follow the domain.** The plan's snippet used `projects.dir` and
   `projects.recent`; the domain warns about the same settings as `projects_dir` (and has no name at
   all for the recent list). The adapter now uses the path of the `AppSettings` field
   (`projects_dir`, `recent_projects`), so one setting always warns under one name.
2. **`write` copies a section instead of borrowing into it.** The plan's `entry` helper needed an
   `unreachable!` (the plan flagged it). `merge` copies the section, changes it and puts it back:
   the unknown keys of the section survive and there is no `unreachable!`.
3. **A damaged file is never overwritten by a save.** The plan's `save` swallowed a parse error and
   wrote over the file. `save` now moves a file it cannot read aside first, exactly like `load`, so
   the rule "a corrupt file is moved aside, never deleted" holds for both paths. The extra test
   `a_save_never_overwrites_a_file_it_could_not_read` covers it.
4. **The name of a file that is moved aside is unique.** `settings.toml.corrupt-<seconds>` is
   followed by `-1`, `-2`, … when a file with that name already exists, so an older damaged file is
   not overwritten.
5. **`section` needs an explicit lifetime** (`fn section<'a>(table: &'a Table, name: &str) ->
   Option<&'a Table>`); without it the borrow of `name` is ambiguous.

## Review findings (wave A) and what they changed

1. **A save that cannot move a damaged file aside fails instead of overwriting it.** The first
   version only *tried* to move the file aside and went on writing when the move failed, so the
   file the rule protects was destroyed anyway. `save` now returns a `PortError` and leaves the file
   exactly as it was. The test `a_save_that_cannot_move_a_damaged_file_aside_fails_and_leaves_the_file_alone`
   makes the move fail with a file name whose `.corrupt-<seconds>` form is too long for the file
   system (the name a save writes through, `.tmp-<pid>`, still fits) — that fails whoever runs the
   tests, root or not.
2. **Only a regular file is moved aside.** `load` renamed a *directory* to
   `settings.toml.corrupt-<seconds>`, which is the user's own folder and must not be renamed.
   `move_aside` now refuses anything that is not a regular file, so a directory is reported and
   left untouched. The test is `a_directory_is_not_moved_aside`.
3. **An operating system without a settings folder is an error.** `default_settings_path` treated
   every platform that is not macOS as Linux, so Windows got `~/.config/…`. It now refuses an
   unknown platform the way `PluginDirs::for_os` does (the plugin folders are the model in this
   workspace) and returns `Result<PathBuf, UnsupportedPlatform>`. The test is
   `an_unsupported_operating_system_is_an_error`.
