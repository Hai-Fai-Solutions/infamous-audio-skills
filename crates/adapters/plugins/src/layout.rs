//! Where plugins and the catalog's state live on each platform (spec section 6).

use std::path::{Path, PathBuf};

/// The folders and files the catalog uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDirs {
    /// Installed plugins (app-managed folder).
    pub managed: PathBuf,
    /// The catalog's persistent state (enabled plugins, crash list).
    pub state_file: PathBuf,
    /// Folders other software installs CLAP plugins into (read-only, third party).
    pub third_party: Vec<PathBuf>,
}

/// The operating system has no defined plugin folders yet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("plugin folders are not defined for the operating system {0:?} (supported: linux, macos)")]
pub struct UnsupportedPlatform(pub String);

fn absolute(path: Option<&Path>) -> Option<&Path> {
    path.filter(|p| p.is_absolute())
}

impl PluginDirs {
    /// The locations for `os` (`"linux"` or `"macos"`, as in `std::env::consts::OS`); any other
    /// value is an error.
    ///
    /// `xdg_data_home` and `xdg_config_home` are the values of those environment variables; they
    /// count only when absolute, as the XDG Base Directory specification says.
    pub fn for_os(
        os: &str,
        home: &Path,
        xdg_data_home: Option<&Path>,
        xdg_config_home: Option<&Path>,
    ) -> Result<Self, UnsupportedPlatform> {
        match os {
            "macos" => {
                let support = home.join("Library/Application Support/infamous-audio");
                Ok(Self {
                    managed: support.join("plugins"),
                    state_file: support.join("plugins-state.json"),
                    third_party: vec![
                        home.join("Library/Audio/Plug-Ins/CLAP"),
                        PathBuf::from("/Library/Audio/Plug-Ins/CLAP"),
                    ],
                })
            }
            "linux" => {
                let data = absolute(xdg_data_home)
                    .map_or_else(|| home.join(".local/share"), Path::to_path_buf)
                    .join("infamous-audio");
                let config = absolute(xdg_config_home)
                    .map_or_else(|| home.join(".config"), Path::to_path_buf)
                    .join("infamous-audio");
                Ok(Self {
                    managed: data.join("plugins"),
                    state_file: config.join("plugins-state.json"),
                    third_party: vec![
                        home.join(".clap"),
                        PathBuf::from("/usr/lib/clap"),
                        PathBuf::from("/usr/local/lib/clap"),
                    ],
                })
            }
            other => Err(UnsupportedPlatform(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_defaults_follow_the_xdg_base_directories() {
        let dirs = PluginDirs::for_os("linux", Path::new("/home/u"), None, None).unwrap();
        assert_eq!(
            dirs.managed,
            Path::new("/home/u/.local/share/infamous-audio/plugins")
        );
        assert_eq!(
            dirs.state_file,
            Path::new("/home/u/.config/infamous-audio/plugins-state.json")
        );
        assert_eq!(dirs.third_party[0], Path::new("/home/u/.clap"));
        assert!(dirs.third_party.contains(&PathBuf::from("/usr/lib/clap")));
    }

    #[test]
    fn linux_honours_absolute_xdg_values_only() {
        let home = Path::new("/home/u");
        let dirs = PluginDirs::for_os(
            "linux",
            home,
            Some(Path::new("/data")),
            Some(Path::new("relative")),
        )
        .unwrap();
        assert_eq!(dirs.managed, Path::new("/data/infamous-audio/plugins"));
        assert_eq!(
            dirs.state_file,
            Path::new("/home/u/.config/infamous-audio/plugins-state.json")
        );
    }

    #[test]
    fn macos_uses_application_support_and_the_audio_plug_ins_folders() {
        let dirs = PluginDirs::for_os("macos", Path::new("/Users/u"), Some(Path::new("/x")), None)
            .unwrap();
        assert_eq!(
            dirs.managed,
            Path::new("/Users/u/Library/Application Support/infamous-audio/plugins")
        );
        assert_eq!(
            dirs.third_party,
            vec![
                PathBuf::from("/Users/u/Library/Audio/Plug-Ins/CLAP"),
                PathBuf::from("/Library/Audio/Plug-Ins/CLAP"),
            ]
        );
    }

    /// Review finding M15: an unknown operating system is refused, not given Linux paths.
    #[test]
    fn an_unsupported_operating_system_is_an_error() {
        let error = PluginDirs::for_os("windows", Path::new("C:/Users/u"), None, None).unwrap_err();
        assert_eq!(error, UnsupportedPlatform("windows".to_owned()));
        assert!(error.to_string().contains("windows"), "{error}");
        assert!(
            error.to_string().contains("linux"),
            "the message lists what is supported"
        );
    }
}
