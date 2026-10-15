//! Converts `LogSettings` into `EnvFilter` directives.

use infamous_application::LogSettings;

/// `EnvFilter` directive string for `settings`, e.g. `"info,infamous_adapter_engine=debug"`.
pub fn directives(settings: &LogSettings) -> String {
    if !settings.enabled {
        return "off".to_owned();
    }
    let mut parts = vec![settings.level.to_string()];
    parts.extend(
        settings
            .module_levels
            .iter()
            .map(|(module, level)| format!("{module}={level}")),
    );
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{LogLevel, LogSettings};
    use std::path::PathBuf;

    #[test]
    fn global_level_and_module_levels_become_directives() {
        let mut s = LogSettings::with_directory(PathBuf::from("/l"));
        s.level = LogLevel::Warn;
        s.module_levels
            .insert("infamous_adapter_engine".into(), LogLevel::Debug);
        assert_eq!(directives(&s), "warn,infamous_adapter_engine=debug");
    }

    #[test]
    fn disabled_means_off() {
        let s = LogSettings {
            enabled: false,
            ..LogSettings::with_directory(PathBuf::from("/l"))
        };
        assert_eq!(directives(&s), "off");
    }
}
