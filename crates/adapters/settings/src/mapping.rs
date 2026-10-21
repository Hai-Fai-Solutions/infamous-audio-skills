//! Pure mapping between a TOML table and [`AppSettings`].
//!
//! The mapping never fails: a key of the wrong type falls back to its default and produces a
//! warning that names it, a section that is not a table falls back to the defaults of that
//! section and produces a warning that names the section, and the values the domain rejects
//! are sanitized by [`AppSettings::sanitized`]. Keys the file has and this version does not
//! know are ignored.

use std::path::PathBuf;

use infamous_domain::{AppSettings, ExportFormat, ExportMode, SettingsWarning};
use toml::{Table, Value};

/// The named section of the file, if it is one.
///
/// A key that is not a table (`audio = 5` instead of `[audio]`) is a mistake the user must
/// hear about: the section falls back to its defaults and a warning names it. Without the
/// warning the whole section would disappear without a word.
fn section<'a>(
    table: &'a Table,
    name: &'static str,
    warnings: &mut Vec<SettingsWarning>,
) -> Option<&'a Table> {
    let value = table.get(name)?;
    match value.as_table() {
        Some(section) => Some(section),
        None => {
            warnings.push(SettingsWarning {
                field: name,
                message: format!(
                    "{value} is not a table; the defaults of the {name} section are used"
                ),
            });
            None
        }
    }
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

    let audio = section(table, "audio", &mut warnings);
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

    let export = section(table, "export", &mut warnings);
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

    let plugins = section(table, "plugins", &mut warnings);
    if let Some(value) = pick(
        plugins,
        "plugins.allow_third_party",
        "allow_third_party",
        &mut warnings,
        Value::as_bool,
    ) {
        settings.plugins.allow_third_party = value;
    }
    let ui = section(table, "ui", &mut warnings);
    if let Some(value) = pick(
        ui,
        "ui.light_theme",
        "light_theme",
        &mut warnings,
        Value::as_bool,
    ) {
        settings.ui.light_theme = value;
    }

    let projects = section(table, "projects", &mut warnings);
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

    /// A section that is not a table (`audio = 5` instead of `[audio]`) is a mistake the
    /// user must hear about: the section falls back to its defaults, and a warning names
    /// it. Without the warning the whole section would disappear silently.
    #[test]
    fn a_section_that_is_not_a_table_warns_and_uses_the_defaults() {
        let (s, w) = read(&parse("audio = 5\n"));
        assert_eq!(s, AppSettings::default());
        assert_eq!(w.len(), 1, "{w:?}");
        assert_eq!(w[0].field, "audio");
        assert!(w[0].message.contains("audio"), "{:?}", w[0]);
    }

    /// The other sections are still read, and the broken one produces no key warnings of
    /// its own: one warning for the section is enough.
    #[test]
    fn a_section_of_the_wrong_type_does_not_hide_the_other_sections() {
        let (s, w) = read(&parse(
            r#"
            audio = 5
            [export]
            mode = "peak"
            "#,
        ));
        assert_eq!(s.export.mode, ExportMode::Peak);
        assert_eq!(s.audio.buffer_frames, 256);
        assert_eq!(w.len(), 1, "{w:?}");
        assert_eq!(w[0].field, "audio");
    }

    /// Every known section is checked: a wrong type anywhere is reported.
    #[test]
    fn every_section_of_the_wrong_type_is_reported() {
        let (s, w) = read(&parse(
            r#"
            audio = 5
            export = "loudness"
            plugins = true
            ui = 1.5
            projects = []
            "#,
        ));
        assert_eq!(s, AppSettings::default());
        let fields: Vec<_> = w.iter().map(|x| x.field).collect();
        assert_eq!(fields, ["audio", "export", "plugins", "ui", "projects"]);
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
