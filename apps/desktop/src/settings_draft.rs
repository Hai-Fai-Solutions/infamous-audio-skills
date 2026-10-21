//! An editable copy of the settings and the bindings that edit it.
//!
//! The settings screen edits a **draft**: a copy of the settings the app runs with.
//! Nothing reaches the application until the user presses Apply, and nothing is
//! written to the settings file before that either.
//!
//! The draft is **read-your-writes**: a binding reports the value the user just chose,
//! without waiting for a round trip, so a widget never jumps back under the pointer.
//!
//! This module is plain Rust: it is tested without a window, with
//! `cargo test -p infamous-desktop --no-default-features settings_draft`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use infamous_application::Command;
use infamous_domain::{AppSettings, ExportFormat, ExportMode};
use infamous_ui_kit::binding::{BindingError, MetaError, ParamBinding, ParamKind, ParamMeta};
use infamous_ui_kit::value::{Normalized, ValueFormat, ValueRange};

/// The settings being edited.
///
/// The draft keeps the settings it started from, so it can say what changed and what
/// a restart would bring.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsDraft {
    /// The settings the draft started from.
    original: AppSettings,
    /// The settings as they are now.
    edited: AppSettings,
}

impl From<AppSettings> for SettingsDraft {
    fn from(settings: AppSettings) -> Self {
        Self {
            original: settings.clone(),
            edited: settings,
        }
    }
}

impl SettingsDraft {
    /// The edited settings.
    pub fn settings(&self) -> &AppSettings {
        &self.edited
    }

    /// The settings the draft started from.
    pub fn original(&self) -> &AppSettings {
        &self.original
    }

    /// Chooses the buffer size by its index in [`AppSettings::BUFFER_CHOICES`].
    ///
    /// An index that is not one of the offered sizes is ignored: the draft only ever
    /// holds a size the domain accepts.
    pub fn set_buffer_index(&mut self, index: usize) {
        if let Some(frames) = AppSettings::BUFFER_CHOICES.get(index) {
            self.edited.audio.buffer_frames = *frames;
        }
    }

    /// Names the audio device; an empty name means the system default.
    pub fn set_device(&mut self, name: &str) {
        let name = name.trim();
        self.edited.audio.device = (!name.is_empty()).then(|| name.to_owned());
    }

    /// Chooses how an export is finalised.
    pub fn set_export_mode(&mut self, mode: ExportMode) {
        self.edited.export.mode = mode;
    }

    /// Chooses the format of an exported file.
    pub fn set_export_format(&mut self, format: ExportFormat) {
        self.edited.export.format = format;
    }

    /// Chooses the loudness target of an export.
    pub fn set_target_lufs(&mut self, value: f64) {
        self.edited.export.target_lufs = value;
    }

    /// Chooses the true-peak ceiling of an export.
    pub fn set_ceiling_db(&mut self, value: f64) {
        self.edited.export.ceiling_db = value;
    }

    /// Allows (or forbids) third-party plugins.
    pub fn set_allow_third_party(&mut self, on: bool) {
        self.edited.plugins.allow_third_party = on;
    }

    /// Chooses the light theme instead of the dark one.
    pub fn set_light_theme(&mut self, on: bool) {
        self.edited.ui.light_theme = on;
    }

    /// Chooses where the new and open dialogs start.
    pub fn set_projects_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.edited.projects_dir = dir;
    }

    /// Whether anything differs from what the draft started from.
    pub fn is_changed(&self) -> bool {
        self.edited != self.original
    }

    /// The settings that only apply after a restart and differ from those the app
    /// **started** with.
    ///
    /// The audio buffer, the audio device and the third-party switch are read once, when
    /// the engine and the plugin catalogue are built, so a change to them only takes
    /// effect at the next start.
    pub fn restart_needed(&self, running: &AppSettings) -> Vec<&'static str> {
        let mut list = Vec::new();
        if self.edited.audio.buffer_frames != running.audio.buffer_frames {
            list.push("audio buffer");
        }
        if self.edited.audio.device != running.audio.device {
            list.push("audio device");
        }
        if self.edited.plugins.allow_third_party != running.plugins.allow_third_party {
            list.push("third-party plugins");
        }
        list
    }

    /// `SetSettings` with the edited value.
    pub fn command(&self) -> Command {
        Command::SetSettings(Box::new(self.edited.clone()))
    }
}

/// The line the settings screen shows when a setting only takes effect at the next
/// start.
///
/// Empty when everything the draft changed takes effect at once.
pub fn restart_notice(draft: &SettingsDraft, running: &AppSettings) -> String {
    let list = draft.restart_needed(running);
    if list.is_empty() {
        return String::new();
    }
    format!("Takes effect after restart: {}", list.join(", "))
}

/// Which setting a binding edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftField {
    /// The size of the audio buffer, in frames.
    Buffer,
    /// How an export is finalised.
    ExportMode,
    /// The format of an exported file.
    ExportFormat,
    /// The loudness target of an export.
    TargetLufs,
    /// The true-peak ceiling of an export.
    CeilingDb,
    /// Whether third-party plugins may be loaded.
    ThirdParty,
    /// Whether the window is light instead of dark.
    LightTheme,
}

/// A ui-kit parameter over one field of the draft.
///
/// The binding edits the draft and nothing else: it sends no command and opens no
/// gesture, so the settings screen is free to throw the draft away.
pub struct DraftBinding {
    /// What the widget needs to know about the parameter.
    meta: ParamMeta,
    /// Which field of the draft this binding edits.
    field: DraftField,
    /// The draft being edited.
    draft: Rc<RefCell<SettingsDraft>>,
    /// The value written last and the plain value it stands for.
    ///
    /// The plain value is what tells the binding whether the draft still holds what
    /// was written: when it does, the written value is the truth (the ui-kit's
    /// read-your-writes contract); when it does not, the draft was changed elsewhere
    /// and the draft's own value is the truth.
    optimistic: Cell<Option<(Normalized, f64)>>,
}

/// The range of a plain value; the constants of this module are always valid, so a
/// refused range falls back to the unit range rather than panicking.
fn range(min: f32, max: f32) -> ValueRange {
    ValueRange::linear(min, max).unwrap_or(ValueRange::UNIT)
}

/// The default of a parameter, inside its range.
fn default_in(range: ValueRange, value: f64) -> f32 {
    if value.is_finite() {
        let value = value as f32;
        value.clamp(range.min(), range.max())
    } else {
        range.min()
    }
}

/// The names of the buffer sizes, in the order the settings offer them.
fn buffer_names() -> Vec<String> {
    AppSettings::BUFFER_CHOICES
        .iter()
        .map(|frames| frames.to_string())
        .collect()
}

/// The index of the buffer size in [`AppSettings::BUFFER_CHOICES`].
fn buffer_index(settings: &AppSettings) -> usize {
    AppSettings::BUFFER_CHOICES
        .iter()
        .position(|frames| *frames == settings.audio.buffer_frames)
        .unwrap_or(2)
}

/// The metadata of one field of the draft.
///
/// The kit refuses a parameter it cannot describe, and everything here is described
/// by constants: a refused parameter is a bug in this file, not in the user's data.
fn meta_of(field: DraftField, current: &AppSettings) -> Result<ParamMeta, MetaError> {
    match field {
        DraftField::Buffer => ParamMeta::choice(
            "buffer",
            "Audio buffer (frames)",
            buffer_names(),
            buffer_index(current),
        ),
        DraftField::ExportMode => ParamMeta::choice(
            "export-mode",
            "Export finishing",
            vec!["Loudness".to_owned(), "Peak".to_owned()],
            usize::from(current.export.mode == ExportMode::Peak),
        ),
        DraftField::ExportFormat => ParamMeta::choice(
            "export-format",
            "Export format",
            vec!["32-bit float".to_owned(), "24-bit".to_owned()],
            usize::from(current.export.format == ExportFormat::Pcm24),
        ),
        DraftField::TargetLufs => {
            let range = range(-40.0, -6.0);
            ParamMeta::continuous(
                "target-lufs",
                "Loudness target",
                range,
                default_in(range, current.export.target_lufs),
                ValueFormat::Number {
                    precision: 1,
                    suffix: " LUFS".into(),
                },
            )
        }
        DraftField::CeilingDb => {
            let range = range(-12.0, 0.0);
            ParamMeta::continuous(
                "ceiling",
                "True-peak ceiling",
                range,
                default_in(range, current.export.ceiling_db),
                ValueFormat::Db { precision: 1 },
            )
        }
        DraftField::ThirdParty => ParamMeta::toggle(
            "third-party",
            "Third-party plugins (experimental)",
            current.plugins.allow_third_party,
        ),
        DraftField::LightTheme => {
            ParamMeta::toggle("light-theme", "Light theme", current.ui.light_theme)
        }
    }
}

impl DraftBinding {
    /// A binding for `field` of `draft`.
    ///
    /// The metadata is read once, when the widget is built: the kit treats it as
    /// immutable, so a binding that outlives a change of the draft would show the old
    /// options.
    pub fn new(field: DraftField, draft: Rc<RefCell<SettingsDraft>>) -> Result<Self, MetaError> {
        let meta = meta_of(field, draft.borrow().settings())?;
        Ok(Self {
            meta,
            field,
            draft,
            optimistic: Cell::new(None),
        })
    }

    /// How many options the field offers.
    fn option_count(&self) -> usize {
        match self.meta.kind() {
            ParamKind::Choice(options) => options.len(),
            _ => 1,
        }
    }

    /// The index of the option a normalised value names.
    fn index_of(&self, value: Normalized) -> usize {
        let last = self.option_count().saturating_sub(1);
        (value.get() * last as f32).round() as usize
    }

    /// The plain value of the field in `settings`: the number the draft holds.
    fn plain_of(&self, settings: &AppSettings) -> f64 {
        match self.field {
            DraftField::Buffer => f64::from(settings.audio.buffer_frames),
            DraftField::ExportMode => f64::from(u8::from(settings.export.mode == ExportMode::Peak)),
            DraftField::ExportFormat => {
                f64::from(u8::from(settings.export.format == ExportFormat::Pcm24))
            }
            DraftField::TargetLufs => settings.export.target_lufs,
            DraftField::CeilingDb => settings.export.ceiling_db,
            DraftField::ThirdParty => f64::from(u8::from(settings.plugins.allow_third_party)),
            DraftField::LightTheme => f64::from(u8::from(settings.ui.light_theme)),
        }
    }

    /// The normalised value of the field in `settings`.
    fn normalized_of(&self, settings: &AppSettings) -> Normalized {
        let last = self.option_count().saturating_sub(1).max(1) as f32;
        match self.field {
            DraftField::Buffer => Normalized::new(buffer_index(settings) as f32 / last),
            DraftField::ExportMode => Normalized::new(f32::from(u8::from(
                settings.export.mode == ExportMode::Peak,
            ))),
            DraftField::ExportFormat => Normalized::new(f32::from(u8::from(
                settings.export.format == ExportFormat::Pcm24,
            ))),
            DraftField::TargetLufs => self
                .meta
                .range()
                .to_normalized(settings.export.target_lufs as f32),
            DraftField::CeilingDb => self
                .meta
                .range()
                .to_normalized(settings.export.ceiling_db as f32),
            DraftField::ThirdParty => {
                Normalized::new(f32::from(u8::from(settings.plugins.allow_third_party)))
            }
            DraftField::LightTheme => Normalized::new(f32::from(u8::from(settings.ui.light_theme))),
        }
    }
}

impl ParamBinding for DraftBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let draft = self.draft.borrow();
        let settings = draft.settings();
        let plain = self.plain_of(settings);
        match self.optimistic.get() {
            // The draft still holds what was written: the written value is the truth
            // until the draft moves.
            Some((written, seen)) if seen == plain => written,
            _ => self.normalized_of(settings),
        }
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let on = value.get() >= 0.5;
        let mut draft = self.draft.borrow_mut();
        match self.field {
            DraftField::Buffer => draft.set_buffer_index(self.index_of(value)),
            DraftField::ExportMode => draft.set_export_mode(if on {
                ExportMode::Peak
            } else {
                ExportMode::Loudness
            }),
            DraftField::ExportFormat => draft.set_export_format(if on {
                ExportFormat::Pcm24
            } else {
                ExportFormat::Float32
            }),
            DraftField::TargetLufs => {
                draft.set_target_lufs(f64::from(self.meta.range().to_plain(value)))
            }
            DraftField::CeilingDb => {
                draft.set_ceiling_db(f64::from(self.meta.range().to_plain(value)))
            }
            DraftField::ThirdParty => draft.set_allow_third_party(on),
            DraftField::LightTheme => draft.set_light_theme(on),
        }
        let plain = self.plain_of(draft.settings());
        self.optimistic.set(Some((value, plain)));
        Ok(())
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_ui_kit::binding::ParamKind;
    use infamous_ui_kit::value::Normalized;

    fn draft() -> SettingsDraft {
        SettingsDraft::from(AppSettings::default())
    }

    #[test]
    fn a_fresh_draft_is_unchanged_and_edits_mark_it_changed() {
        let mut d = draft();
        assert!(!d.is_changed());
        d.set_target_lufs(-16.0);
        assert!(d.is_changed());
        d.set_target_lufs(-23.0);
        assert!(!d.is_changed(), "putting the value back is no change");
    }

    #[test]
    fn the_buffer_is_chosen_by_index_and_bad_indexes_are_ignored() {
        let mut d = draft();
        d.set_buffer_index(4);
        assert_eq!(d.settings().audio.buffer_frames, 1024);
        d.set_buffer_index(99);
        assert_eq!(d.settings().audio.buffer_frames, 1024);
    }

    #[test]
    fn an_empty_device_name_means_the_system_default() {
        let mut d = draft();
        d.set_device("USB Interface");
        assert_eq!(d.settings().audio.device.as_deref(), Some("USB Interface"));
        d.set_device("   ");
        assert_eq!(d.settings().audio.device, None);
    }

    #[test]
    fn some_settings_need_a_restart_and_the_screen_says_which() {
        let running = AppSettings::default();
        let mut d = draft();
        assert!(d.restart_needed(&running).is_empty());
        d.set_buffer_index(0);
        d.set_device("X");
        d.set_allow_third_party(true);
        d.set_light_theme(true);
        d.set_target_lufs(-16.0);
        assert_eq!(
            d.restart_needed(&running),
            ["audio buffer", "audio device", "third-party plugins"]
        );
    }

    #[test]
    fn apply_sends_the_whole_settings_value() {
        let mut d = draft();
        d.set_export_mode(infamous_domain::ExportMode::Peak);
        match d.command() {
            Command::SetSettings(s) => assert_eq!(s.export.mode, infamous_domain::ExportMode::Peak),
            other => panic!("unexpected {other:?}"),
        }
    }

    fn binding(field: DraftField, d: &Rc<RefCell<SettingsDraft>>) -> DraftBinding {
        DraftBinding::new(field, d.clone()).expect("a draft field always has a parameter")
    }

    #[test]
    fn bindings_edit_the_draft_and_read_it_back() {
        let d = Rc::new(RefCell::new(draft()));
        let lufs = binding(DraftField::TargetLufs, &d);
        lufs.set_normalized(Normalized::new(1.0)).unwrap();
        assert_eq!(d.borrow().settings().export.target_lufs, -6.0);
        lufs.set_normalized(Normalized::new(0.0)).unwrap();
        assert_eq!(d.borrow().settings().export.target_lufs, -40.0);
        assert!((binding(DraftField::TargetLufs, &d).normalized().get() - 0.0).abs() < 1e-6);
        let ceiling = binding(DraftField::CeilingDb, &d);
        ceiling.set_normalized(Normalized::new(1.0)).unwrap();
        assert_eq!(d.borrow().settings().export.ceiling_db, 0.0);

        binding(DraftField::ThirdParty, &d)
            .set_normalized(Normalized::new(1.0))
            .unwrap();
        assert!(d.borrow().settings().plugins.allow_third_party);
        binding(DraftField::LightTheme, &d)
            .set_normalized(Normalized::new(1.0))
            .unwrap();
        assert!(d.borrow().settings().ui.light_theme);

        let mode = binding(DraftField::ExportMode, &d);
        mode.set_normalized(Normalized::new(1.0)).unwrap();
        assert_eq!(
            d.borrow().settings().export.mode,
            infamous_domain::ExportMode::Peak
        );
        assert_eq!(mode.normalized().get(), 1.0);

        let buffer = binding(DraftField::Buffer, &d);
        buffer.set_normalized(Normalized::new(0.0)).unwrap();
        assert_eq!(d.borrow().settings().audio.buffer_frames, 64);
        assert_eq!(binding(DraftField::Buffer, &d).normalized().get(), 0.0);
        buffer.set_normalized(Normalized::new(1.0)).unwrap();
        assert_eq!(d.borrow().settings().audio.buffer_frames, 2048);
    }

    #[test]
    fn choice_bindings_describe_their_options() {
        let d = Rc::new(RefCell::new(draft()));
        let kind = |f| binding(f, &d).meta().kind().clone();
        assert!(
            matches!(kind(DraftField::Buffer), ParamKind::Choice(o) if o == ["64", "128", "256", "512", "1024", "2048"])
        );
        assert!(
            matches!(kind(DraftField::ExportMode), ParamKind::Choice(o) if o == ["Loudness", "Peak"])
        );
        assert!(
            matches!(kind(DraftField::ExportFormat), ParamKind::Choice(o) if o == ["32-bit float", "24-bit"])
        );
        assert!(matches!(kind(DraftField::ThirdParty), ParamKind::Toggle));
    }

    /// Every binding of the draft satisfies the ui-kit's binding contract: it reports
    /// the value that was just written, without waiting for a round trip.
    #[test]
    fn every_draft_binding_satisfies_the_ui_kit_contract() {
        let d = Rc::new(RefCell::new(draft()));
        for field in [
            DraftField::Buffer,
            DraftField::ExportMode,
            DraftField::ExportFormat,
            DraftField::TargetLufs,
            DraftField::CeilingDb,
            DraftField::ThirdParty,
            DraftField::LightTheme,
        ] {
            let binding = binding(field, &d);
            infamous_ui_kit::binding::conformance::check(&binding)
                .unwrap_or_else(|error| panic!("{field:?}: {error}"));
        }
    }

    /// The draft only ever produces settings the domain accepts: a value that the
    /// domain would replace with its default would be a silent surprise.
    #[test]
    fn the_draft_only_produces_valid_settings() {
        let mut d = draft();
        d.set_buffer_index(5);
        d.set_device("  ");
        d.set_export_mode(infamous_domain::ExportMode::Peak);
        d.set_export_format(infamous_domain::ExportFormat::Pcm24);
        d.set_target_lufs(-6.0);
        d.set_ceiling_db(0.0);
        d.set_allow_third_party(true);
        d.set_light_theme(true);
        let (settings, warnings) = d.settings().clone().sanitized();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(settings, *d.settings());
    }

    /// The name of the device is trimmed: a name of spaces means the system default.
    #[test]
    fn the_device_name_is_trimmed() {
        let mut d = draft();
        d.set_device("  USB  ");
        assert_eq!(d.settings().audio.device.as_deref(), Some("USB"));
    }
}
