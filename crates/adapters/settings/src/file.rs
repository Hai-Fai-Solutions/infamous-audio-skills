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

/// `<config dir>/infamous-audio/settings.toml` for the platform.
///
/// `os` is the value of [`std::env::consts::OS`]; `xdg_config_home` is `$XDG_CONFIG_HOME` on
/// Linux and is ignored when it is not an absolute path.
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
    fn move_aside(&self) -> Result<PathBuf, String> {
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
                match self.move_aside() {
                    Ok(aside) => tracing::warn!(
                        reason = %reason,
                        aside = %aside.display(),
                        "the settings file could not be read and was moved aside"
                    ),
                    Err(e) => tracing::warn!(
                        reason = %reason,
                        error = %e,
                        "the settings file could not be read and could not be moved aside"
                    ),
                }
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
            default_settings_path("linux", home, None),
            Path::new("/home/me/.config/infamous-audio/settings.toml")
        );
        assert_eq!(
            default_settings_path("linux", home, Some(Path::new("/cfg"))),
            Path::new("/cfg/infamous-audio/settings.toml")
        );
        assert_eq!(
            default_settings_path("macos", home, Some(Path::new("/cfg"))),
            Path::new("/home/me/Library/Application Support/infamous-audio/settings.toml")
        );
    }

    #[test]
    fn a_relative_xdg_config_home_is_ignored() {
        let home = Path::new("/home/me");
        assert_eq!(
            default_settings_path("linux", home, Some(Path::new("relative"))),
            Path::new("/home/me/.config/infamous-audio/settings.toml")
        );
    }
}
