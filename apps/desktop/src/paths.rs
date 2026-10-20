//! Where the app keeps its files on each platform (spec section 7, overview section 3).

use std::path::{Path, PathBuf};

/// Overrides from the XDG environment variables; only absolute values count.
#[derive(Debug, Clone, Default)]
pub struct XdgDirs {
    /// `XDG_CONFIG_HOME`.
    pub config: Option<PathBuf>,
    /// `XDG_STATE_HOME`.
    pub state: Option<PathBuf>,
}

/// Every location the composition root needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `settings.toml`.
    pub settings_file: PathBuf,
    /// Log files.
    pub log_dir: PathBuf,
    /// The status snapshot for the diagnostics MCP server.
    pub status_file: PathBuf,
    /// The plugin catalogue's crash ledger (the enabled plugins and the crash list).
    ///
    /// It is the app's own state, so it lives with the status file and never in a place the
    /// app does not control: a test that builds a runtime must not write into the user's
    /// home, and the ledger is a leased file that a running app would refuse.
    pub plugin_state_file: PathBuf,
    /// The first-party `.clap` bundles and their manifest.
    pub bundled_plugins: PathBuf,
}

fn absolute(dir: &Option<PathBuf>) -> Option<&Path> {
    dir.as_deref().filter(|p| p.is_absolute())
}

impl Paths {
    /// The platform's locations.
    ///
    /// `os` is the value of [`std::env::consts::OS`]; the XDG overrides count only when they
    /// are absolute, as the XDG Base Directory specification says. macOS keeps its files in
    /// its own library folders and ignores the XDG variables.
    pub fn for_os(os: &str, home: &Path, xdg: &XdgDirs, exe_dir: &Path) -> Self {
        let bundled_plugins = exe_dir.join("plugins");
        if os == "macos" {
            let support = home.join("Library/Application Support/infamous-audio");
            return Self {
                settings_file: support.join("settings.toml"),
                log_dir: home.join("Library/Logs/infamous-audio"),
                status_file: support.join("status.json"),
                plugin_state_file: support.join("plugins-state.json"),
                bundled_plugins,
            };
        }
        let config = absolute(&xdg.config).map_or_else(|| home.join(".config"), Path::to_path_buf);
        let state =
            absolute(&xdg.state).map_or_else(|| home.join(".local/state"), Path::to_path_buf);
        Self {
            settings_file: config.join("infamous-audio/settings.toml"),
            log_dir: state.join("infamous-audio/logs"),
            status_file: state.join("infamous-audio/status.json"),
            plugin_state_file: state.join("infamous-audio/plugins-state.json"),
            bundled_plugins,
        }
    }

    /// Everything below `root`; the plugin folder is `root/plugins` (tests install fixtures there).
    pub fn under(root: &Path) -> Self {
        Self {
            settings_file: root.join("config/settings.toml"),
            log_dir: root.join("logs"),
            status_file: root.join("state/status.json"),
            plugin_state_file: root.join("state/plugins-state.json"),
            bundled_plugins: root.join("plugins"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn none() -> XdgDirs {
        XdgDirs {
            config: None,
            state: None,
        }
    }

    #[test]
    fn linux_defaults_follow_the_xdg_layout() {
        let p = Paths::for_os(
            "linux",
            Path::new("/home/me"),
            &none(),
            Path::new("/opt/ia"),
        );
        assert_eq!(
            p.settings_file,
            Path::new("/home/me/.config/infamous-audio/settings.toml")
        );
        assert_eq!(
            p.log_dir,
            Path::new("/home/me/.local/state/infamous-audio/logs")
        );
        assert_eq!(
            p.status_file,
            Path::new("/home/me/.local/state/infamous-audio/status.json")
        );
        assert_eq!(p.bundled_plugins, Path::new("/opt/ia/plugins"));
    }

    #[test]
    fn absolute_xdg_overrides_are_used_and_relative_ones_ignored() {
        let xdg = XdgDirs {
            config: Some("/cfg".into()),
            state: Some("relative".into()),
        };
        let p = Paths::for_os("linux", Path::new("/home/me"), &xdg, Path::new("/x"));
        assert_eq!(
            p.settings_file,
            Path::new("/cfg/infamous-audio/settings.toml")
        );
        assert_eq!(
            p.log_dir,
            Path::new("/home/me/.local/state/infamous-audio/logs")
        );
    }

    #[test]
    fn macos_uses_library_folders() {
        let p = Paths::for_os(
            "macos",
            Path::new("/Users/me"),
            &none(),
            Path::new("/Applications/ia.app/Contents/MacOS"),
        );
        assert_eq!(
            p.settings_file,
            Path::new("/Users/me/Library/Application Support/infamous-audio/settings.toml")
        );
        assert_eq!(
            p.log_dir,
            Path::new("/Users/me/Library/Logs/infamous-audio")
        );
        assert_eq!(
            p.status_file,
            Path::new("/Users/me/Library/Application Support/infamous-audio/status.json")
        );
    }

    #[test]
    fn under_puts_everything_below_one_folder() {
        let p = Paths::under(Path::new("/tmp/t"));
        for path in [&p.settings_file, &p.log_dir, &p.status_file] {
            assert!(path.starts_with("/tmp/t"), "{path:?}");
        }
    }

    /// The plugin catalogue's crash ledger is the app's own state: it belongs with the
    /// status file, not in the user's config folder and never in a place the app does not
    /// control (a test must not write into the user's home).
    #[test]
    fn the_plugin_ledger_lives_with_the_app_s_own_state() {
        let p = Paths::for_os(
            "linux",
            Path::new("/home/me"),
            &none(),
            Path::new("/opt/ia"),
        );
        assert_eq!(
            p.plugin_state_file,
            Path::new("/home/me/.local/state/infamous-audio/plugins-state.json")
        );
        let p = Paths::for_os(
            "macos",
            Path::new("/Users/me"),
            &none(),
            Path::new("/Applications/ia.app/Contents/MacOS"),
        );
        assert_eq!(
            p.plugin_state_file,
            Path::new("/Users/me/Library/Application Support/infamous-audio/plugins-state.json")
        );
        let p = Paths::under(Path::new("/tmp/t"));
        assert!(
            p.plugin_state_file.starts_with("/tmp/t"),
            "{:?}",
            p.plugin_state_file
        );
    }
}
