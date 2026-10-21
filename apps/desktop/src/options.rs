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
    /// `--data-dir` puts the app's own files (settings, logs, status) below one folder
    /// (what the tests and the CI smoke test use); the plugin layout — the crash ledger
    /// and the installed plugins — stays where the platform says, because the CLI shares
    /// it with the app. Without `--data-dir` the platform's own folders are used.
    pub fn to_bootstrap(&self, os: &str, home: &Path, xdg: &XdgDirs, exe_dir: &Path) -> Options {
        let platform = Paths::for_os(os, home, xdg, exe_dir);
        let paths = match &self.data_dir {
            Some(root) => Paths::sandboxed(root, platform),
            None => platform,
        };
        Options {
            paths,
            fake_audio: self.fake_audio,
            allow_third_party_override: self.allow_third_party.then_some(true),
            writer: None,
        }
    }
}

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

    /// The plugin crash ledger is **shared state**: the desktop app and the CLI must open
    /// the same file, or the app forgets what the CLI enabled (and what the app enabled
    /// itself) and the CLI never sees the app's crash suspects.
    ///
    /// `--data-dir` sandboxes the app's **own** files — the settings, the logs and the
    /// status snapshot, exactly as the flag says. It must **not** move the shared ledger
    /// into the sandbox: a plugin that was enabled would then be forgotten as soon as the
    /// app is started again, and the CLI would keep its own, empty ledger.
    #[test]
    fn the_data_dir_sandbox_does_not_move_the_shared_plugin_ledger() {
        let cli = parse(&["--data-dir", "/tmp/t"]);
        let options = cli.to_bootstrap(
            "linux",
            Path::new("/home/me"),
            &Default::default(),
            Path::new("/opt"),
        );
        assert_eq!(
            options.paths.plugin_state_file,
            Path::new("/home/me/.config/infamous-audio/plugins-state.json"),
            "the sandbox moved the shared plugin ledger away from the platform's place"
        );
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
