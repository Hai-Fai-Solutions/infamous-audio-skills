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
  - `default_settings_path(os: &str, home: &Path, xdg_config_home: Option<&Path>) -> PathBuf`.

- [ ] **Step 1: Crate skeleton**

`Cargo.toml` mirrors the storage crate's (name `infamous-adapter-settings`, description "settings.toml
for infamous-audio."), dependencies `infamous-application`, `infamous-domain`, `toml`, `tracing`,
`thiserror`? (not needed), dev-dependency `tempfile`. Register the member and workspace dependency. The
file modules are `mapping` (pure `Table` ⇄ `AppSettings`) and `file` (I/O).

- [ ] **Step 2: Write the failing mapping tests**

`src/mapping.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_domain::{ExportFormat, ExportMode};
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
        assert_eq!(fields, ["audio.buffer_frames", "export.mode", "export.format", "ui.light_theme"]);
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

use std::path::PathBuf;

use infamous_domain::{AppSettings, ExportFormat, ExportMode, SettingsWarning};
use toml::{Table, Value};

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
            warnings.push(SettingsWarning { field, message: format!("{value} is not valid here; using the default") });
            None
        }
    }
}

fn float(v: &Value) -> Option<f64> {
    v.as_float().or_else(|| v.as_integer().map(|i| i as f64))
}

/// Reads the settings and sanitizes them. Returns every warning, in field order.
pub(crate) fn read(table: &Table) -> (AppSettings, Vec<SettingsWarning>) {
    let mut w = Vec::new();
    let mut s = AppSettings::default();
    let audio = section(table, "audio");
    if let Some(v) = pick(audio, "audio.buffer_frames", "buffer_frames", &mut w, |v| v.as_integer().and_then(|i| u32::try_from(i).ok())) {
        s.audio.buffer_frames = v;
    }
    if let Some(v) = pick(audio, "audio.device", "device", &mut w, |v| v.as_str().map(str::to_owned)) {
        s.audio.device = Some(v);
    }
    let export = section(table, "export");
    if let Some(v) = pick(export, "export.mode", "mode", &mut w, |v| match v.as_str()? {
        "loudness" => Some(ExportMode::Loudness),
        "peak" => Some(ExportMode::Peak),
        _ => None,
    }) {
        s.export.mode = v;
    }
    if let Some(v) = pick(export, "export.target_lufs", "target_lufs", &mut w, float) {
        s.export.target_lufs = v;
    }
    if let Some(v) = pick(export, "export.ceiling_db", "ceiling_db", &mut w, float) {
        s.export.ceiling_db = v;
    }
    if let Some(v) = pick(export, "export.format", "format", &mut w, |v| match v.as_str()? {
        "float32" => Some(ExportFormat::Float32),
        "pcm24" => Some(ExportFormat::Pcm24),
        _ => None,
    }) {
        s.export.format = v;
    }
    if let Some(v) = pick(section(table, "plugins"), "plugins.allow_third_party", "allow_third_party", &mut w, Value::as_bool) {
        s.plugins.allow_third_party = v;
    }
    if let Some(v) = pick(section(table, "ui"), "ui.light_theme", "light_theme", &mut w, Value::as_bool) {
        s.ui.light_theme = v;
    }
    let projects = section(table, "projects");
    if let Some(v) = pick(projects, "projects.dir", "dir", &mut w, |v| v.as_str().map(PathBuf::from)) {
        s.projects_dir = Some(v);
    }
    if let Some(v) = pick(projects, "projects.recent", "recent", &mut w, |v| {
        v.as_array()?.iter().map(|x| x.as_str().map(PathBuf::from)).collect::<Option<Vec<_>>>()
    }) {
        s.recent_projects = v;
    }
    let (s, mut domain_warnings) = s.sanitized();
    w.append(&mut domain_warnings);
    (s, w)
}

fn entry<'a>(table: &'a mut Table, name: &str) -> &'a mut Table {
    let value = table.entry(name.to_owned()).or_insert_with(|| Value::Table(Table::new()));
    if !value.is_table() {
        *value = Value::Table(Table::new());
    }
    match value {
        Value::Table(t) => t,
        _ => unreachable!("the entry was just made a table"),
    }
}

/// Merges `settings` into `table`, leaving every key it does not know untouched.
pub(crate) fn write(table: &mut Table, s: &AppSettings) {
    let audio = entry(table, "audio");
    audio.insert("buffer_frames".into(), Value::Integer(i64::from(s.audio.buffer_frames)));
    match &s.audio.device {
        Some(d) => audio.insert("device".into(), Value::String(d.clone())),
        None => audio.remove("device"),
    };
    let export = entry(table, "export");
    export.insert("mode".into(), Value::String(match s.export.mode { ExportMode::Loudness => "loudness", ExportMode::Peak => "peak" }.into()));
    export.insert("target_lufs".into(), Value::Float(s.export.target_lufs));
    export.insert("ceiling_db".into(), Value::Float(s.export.ceiling_db));
    export.insert("format".into(), Value::String(match s.export.format { ExportFormat::Float32 => "float32", ExportFormat::Pcm24 => "pcm24" }.into()));
    entry(table, "plugins").insert("allow_third_party".into(), Value::Boolean(s.plugins.allow_third_party));
    entry(table, "ui").insert("light_theme".into(), Value::Boolean(s.ui.light_theme));
    let projects = entry(table, "projects");
    match &s.projects_dir {
        Some(d) => projects.insert("dir".into(), Value::String(d.to_string_lossy().into_owned())),
        None => projects.remove("dir"),
    };
    projects.insert(
        "recent".into(),
        Value::Array(s.recent_projects.iter().map(|p| Value::String(p.to_string_lossy().into_owned())).collect()),
    );
}
```

(`unreachable!` is allowed? The workspace denies `panic`, `todo`, `unwrap`, `expect`, not `unreachable`;
if clippy objects, restructure `entry` to return `&mut Table` via `if let Value::Table(t) = value`
with a fallback `Table` leaked into a local — keep it simple.)

Run: `cargo test -p infamous-adapter-settings mapping` — Expected: 7 passed.

- [ ] **Step 5: Write the failing file tests**

`src/file.rs`, tests only (`mod file; pub use file::{FileSettings, LoadedSettings, default_settings_path};` in `lib.rs`):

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
        assert!(text.contains("[experimental]") && text.contains("flag = true"), "{text}");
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
        let moved: Vec<_> = std::fs::read_dir(dir.path().join("infamous-audio")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(moved.iter().any(|n| n.starts_with("settings.toml.corrupt-")), "{moved:?}");
        // and saving works again afterwards
        f.save(&AppSettings::default()).unwrap();
    }

    #[test]
    fn invalid_values_in_a_good_file_become_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let f = settings_in(dir.path());
        std::fs::create_dir_all(dir.path().join("infamous-audio")).unwrap();
        std::fs::write(f.path(), "[audio]\nbuffer_frames = 7\n[ui]\nlight_theme = true\n").unwrap();
        let loaded = f.load();
        assert_eq!(loaded.warnings.len(), 1);
        assert!(loaded.settings.ui.light_theme);
        assert_eq!(loaded.settings.audio.buffer_frames, 256);
    }

    #[test]
    fn the_default_path_follows_the_platform_conventions() {
        let home = Path::new("/home/me");
        assert_eq!(default_settings_path("linux", home, None), Path::new("/home/me/.config/infamous-audio/settings.toml"));
        assert_eq!(default_settings_path("linux", home, Some(Path::new("/cfg"))), Path::new("/cfg/infamous-audio/settings.toml"));
        assert_eq!(default_settings_path("macos", home, Some(Path::new("/cfg"))), Path::new("/home/me/Library/Application Support/infamous-audio/settings.toml"));
    }

    #[test]
    fn a_relative_xdg_config_home_is_ignored() {
        let home = Path::new("/home/me");
        assert_eq!(default_settings_path("linux", home, Some(Path::new("relative"))), Path::new("/home/me/.config/infamous-audio/settings.toml"));
    }
}
```

- [ ] **Step 6: Run to verify they fail** — `cargo test -p infamous-adapter-settings file` (FAIL: compile).

- [ ] **Step 7: Implement `file.rs`**

```rust
//! Reading and writing `settings.toml`.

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

/// `<config dir>/infamous-audio/settings.toml` for the platform.
pub fn default_settings_path(os: &str, home: &Path, xdg_config_home: Option<&Path>) -> PathBuf {
    if os == "macos" {
        return home.join("Library/Application Support/infamous-audio/settings.toml");
    }
    let base = match xdg_config_home {
        Some(dir) if dir.is_absolute() => dir.to_path_buf(),
        _ => home.join(".config"),
    };
    base.join("infamous-audio/settings.toml")
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut name = path.file_name().map(std::ffi::OsString::from).unwrap_or_default();
    name.push(format!(".tmp-{}", std::process::id()));
    let temp = path.with_file_name(name);
    let result = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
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

    fn read_table(&self) -> Result<Option<Table>, String> {
        match fs::read_to_string(&self.path) {
            Ok(text) => toml::from_str(&text).map(Some).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Loads the settings; never fails (see the task description).
    pub fn load(&self) -> LoadedSettings {
        match self.read_table() {
            Ok(Some(table)) => {
                let (settings, warnings) = read(&table);
                LoadedSettings { settings, warnings, notice: None }
            }
            Ok(None) => LoadedSettings { settings: AppSettings::default(), warnings: Vec::new(), notice: None },
            Err(reason) => {
                let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let mut name = self.path.file_name().map(std::ffi::OsString::from).unwrap_or_default();
                name.push(format!(".corrupt-{stamp}"));
                let aside = self.path.with_file_name(name);
                let moved = fs::rename(&self.path, &aside);
                let notice = match moved {
                    Ok(()) => format!("settings.toml could not be read ({reason}); it was moved to {} and the defaults are used", aside.display()),
                    Err(e) => format!("settings.toml could not be read ({reason}) and could not be moved aside ({e}); the defaults are used"),
                };
                LoadedSettings { settings: AppSettings::default(), warnings: Vec::new(), notice: Some(notice) }
            }
        }
    }
}

impl SettingsRepository for FileSettings {
    fn save(&self, settings: &AppSettings) -> Result<(), PortError> {
        let mut table = self.read_table().ok().flatten().unwrap_or_default();
        write(&mut table, settings);
        let text = toml::to_string(&table).map_err(|e| PortError(e.to_string()))?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| PortError(format!("{}: {e}", dir.display())))?;
        }
        write_atomic(&self.path, text.as_bytes()).map_err(|e| PortError(format!("{}: {e}", self.path.display())))
    }
}
```

- [ ] **Step 8: Run to verify they pass** — `cargo test -p infamous-adapter-settings` — Expected: 14 passed.

- [ ] **Step 9: Gate and commit**

```bash
mise run rs-check
git add -A Cargo.toml Cargo.lock crates/adapters/settings
git commit -m "feat(settings): settings.toml that survives hand edits and damage"
```
