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
    /// It is the platform's own ledger, the one the CLI uses as well: the two binaries
    /// must see the same crash suspects, and the ledger is guarded by a lease per process.
    /// A test that builds a runtime with [`Paths::under`] puts it in the test's own folder,
    /// so the test never writes into the user's home. [`Paths::sandboxed`] — what
    /// `--data-dir` uses — keeps it at the platform's place: the ledger is shared state,
    /// not one of the app's own files.
    pub plugin_state_file: PathBuf,
    /// Where the plugins the user installed live.
    ///
    /// `None` means the platform's own folder: the CLI installs there too, and the app
    /// must see the plugins the CLI installed. [`Paths::under`] puts them in the app's own
    /// folder instead, so a test never writes into the user's home; [`Paths::sandboxed`]
    /// keeps them where the platform says, because the CLI installs there as well.
    pub managed_plugins: Option<PathBuf>,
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
                // The platform's own folder: the CLI installs there too.
                managed_plugins: None,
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
            // The platform's own ledger, where the CLI keeps it too: the crash list is
            // shared state between two binaries.
            plugin_state_file: config.join("infamous-audio/plugins-state.json"),
            // The platform's own folder: the CLI installs there too.
            managed_plugins: None,
            bundled_plugins,
        }
    }

    /// Everything below `root`; the plugin folder is `root/plugins` (tests install fixtures there).
    ///
    /// This is the **test's** folder: the settings, the logs, the status snapshot *and* the
    /// plugin layout (the crash ledger and the installed plugins) all lie below it, so a
    /// test never writes into the user's home. An app run that only wants its own files
    /// out of the way uses [`Paths::sandboxed`] instead — the plugin layout is shared with
    /// the CLI and stays where the platform says.
    pub fn under(root: &Path) -> Self {
        Self {
            settings_file: root.join("config/settings.toml"),
            log_dir: root.join("logs"),
            status_file: root.join("state/status.json"),
            plugin_state_file: root.join("state/plugins-state.json"),
            managed_plugins: Some(root.join("managed")),
            bundled_plugins: root.join("plugins"),
        }
    }

    /// The platform's locations, with the app's **own** files below `root`.
    ///
    /// This is what `--data-dir` means: the settings, the logs and the status snapshot go
    /// below the folder, so that a run can be kept apart from the user's own files. The
    /// **plugin layout stays where the platform says** — the crash ledger and the installed
    /// plugins are shared with the CLI, not the app's own state:
    ///
    /// * the ledger holds the *enabled* plugins and the crash suspects. A sandbox that
    ///   moved it would give the app and the CLI two different files: the app would
    ///   forget every plugin it enabled as soon as it was started again (with another
    ///   data directory, or without one), and the CLI would keep an empty ledger;
    /// * the installed plugins are the ones the CLI installs too, so the app must see
    ///   them and write them in the same place.
    ///
    /// A test that must not write into the user's home at all uses [`Paths::under`]
    /// instead: it puts the plugin layout into the test's own folder as well.
    pub fn sandboxed(root: &Path, platform: Self) -> Self {
        Self {
            settings_file: root.join("config/settings.toml"),
            log_dir: root.join("logs"),
            status_file: root.join("state/status.json"),
            plugin_state_file: platform.plugin_state_file,
            managed_plugins: platform.managed_plugins,
            bundled_plugins: platform.bundled_plugins,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_adapter_plugins::PluginDirs;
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
        // The installed plugins too: a test must not write into the user's home.
        let managed = p.managed_plugins.expect("a test folder holds them");
        assert!(managed.starts_with("/tmp/t"), "{managed:?}");
    }

    /// The sandbox (`--data-dir`) moves the app's **own** files and nothing else: the
    /// crash ledger and the installed plugins are shared with the CLI, so they stay where
    /// the platform says. A sandbox that moved them would give the app and the CLI two
    /// different ledgers — the app would forget every plugin it enabled, and the CLI
    /// would keep an empty one.
    #[test]
    fn the_sandbox_moves_the_apps_own_files_and_nothing_else() {
        let platform = Paths::for_os(
            "linux",
            Path::new("/home/me"),
            &none(),
            Path::new("/opt/ia"),
        );
        let sandbox = Paths::sandboxed(Path::new("/tmp/t"), platform.clone());
        // The app's own files are below the sandbox.
        for path in [
            &sandbox.settings_file,
            &sandbox.log_dir,
            &sandbox.status_file,
        ] {
            assert!(path.starts_with("/tmp/t"), "{path:?}");
        }
        // The shared plugin layout is where the platform says.
        assert_eq!(sandbox.plugin_state_file, platform.plugin_state_file);
        assert_eq!(sandbox.managed_plugins, platform.managed_plugins);
        assert_eq!(sandbox.bundled_plugins, platform.bundled_plugins);
    }

    /// The app keeps the plugins the user installed in the platform's own folder, because
    /// the CLI installs there too and the app must see them.
    #[test]
    fn the_app_leaves_the_installed_plugins_where_the_platform_says() {
        assert!(
            Paths::for_os(
                "linux",
                Path::new("/home/me"),
                &none(),
                Path::new("/opt/ia")
            )
            .managed_plugins
            .is_none()
        );
        assert!(
            Paths::for_os(
                "macos",
                Path::new("/Users/me"),
                &none(),
                Path::new("/opt/ia")
            )
            .managed_plugins
            .is_none()
        );
    }

    /// The plugin catalogue's crash ledger is the platform's own ledger: the desktop app
    /// and the CLI open the catalogue on the same file, so both see the same crash
    /// suspects. The ledger is guarded by a lease per process, which is what lets a CLI
    /// command run beside a running app without turning its plugins into crash suspects.
    #[test]
    fn the_app_and_the_cli_share_one_plugin_ledger() {
        let home = Path::new("/home/me");
        for xdg in [
            none(),
            XdgDirs {
                config: Some("/cfg".into()),
                state: None,
            },
        ] {
            let paths = Paths::for_os("linux", home, &xdg, Path::new("/opt/ia"));
            // The data home does not take part in the ledger's path.
            let dirs = PluginDirs::for_os("linux", home, None, xdg.config.as_deref())
                .expect("linux has plugin folders");
            assert_eq!(paths.plugin_state_file, dirs.state_file);
        }
        let home = Path::new("/Users/me");
        let paths = Paths::for_os("macos", home, &none(), Path::new("/opt/ia"));
        let dirs = PluginDirs::for_os("macos", home, None, None).expect("macos has plugin folders");
        assert_eq!(paths.plugin_state_file, dirs.state_file);
    }

    /// The sandbox keeps the shared ledger where the platform says it is: the app and the
    /// CLI must open the same file, or the app forgets what the CLI enabled (and what
    /// the app enabled itself) and the CLI never sees the app's crash suspects.
    #[test]
    fn the_sandboxed_app_and_the_cli_share_one_plugin_ledger() {
        let home = Path::new("/home/me");
        let platform = Paths::for_os("linux", home, &none(), Path::new("/opt/ia"));
        let sandbox = Paths::sandboxed(Path::new("/tmp/t"), platform.clone());
        let dirs = PluginDirs::for_os("linux", home, None, None).expect("linux has plugin folders");
        assert_eq!(sandbox.plugin_state_file, dirs.state_file);
        assert_eq!(sandbox.plugin_state_file, platform.plugin_state_file);
    }

    /// A test that builds a runtime must not write into the user's home: the ledger of a
    /// test run lies in the test's own folder, not in the platform's.
    #[test]
    fn a_test_run_keeps_the_plugin_ledger_out_of_the_user_s_home() {
        let p = Paths::under(Path::new("/tmp/t"));
        assert!(
            p.plugin_state_file.starts_with("/tmp/t"),
            "{:?}",
            p.plugin_state_file
        );
    }
}
