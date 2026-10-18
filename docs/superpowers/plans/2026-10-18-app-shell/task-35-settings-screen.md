# Task 35 — Settings screen

> Task 35 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) and
> `api-inventory.md` first.
>
> **Depends on:** Task 28 · **Can run in parallel with:** 29, 30, 32 · **Shared files (append conflicts possible):** desktop hot spots (lib.rs, ui/mod.rs, ui/state.rs, ui/toolbar.rs, shortcuts.rs, assets/shell.css)

An editable copy of the settings (`SettingsDraft`), bindings that let ui-kit widgets edit it, and an
Apply button that sends `SetSettings`. The light/dark switch applies at once (it only changes a class);
the audio buffer, the audio device and the third-party-plugin switch take effect **at the next start**,
and the screen says so (the engine and the plugin catalog are built once, Task 25). Settings the user
cannot get wrong by construction (selectors, bounded sliders) need no error text; the device name is
free text and an empty box means "system default".

**Files:**
- Create: `apps/desktop/src/settings_draft.rs` (headless), `apps/desktop/src/ui/settings.rs` (gui)
- Modify: `apps/desktop/src/{lib.rs,shortcuts.rs}`, `apps/desktop/src/ui/{mod.rs,toolbar.rs}`, `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: `AppSettings`, `ExportMode`, `ExportFormat` (Task 5), `Command::SetSettings`, ui-kit `ParamBinding`,
  `ParamMeta`, `ValueRange`, `ValueFormat`, `Selector`, `Toggle`, `labeled_slider`, `ThemeEvent`.
- Produces (`infamous_desktop::settings_draft`):
  - `SettingsDraft::from(AppSettings)`, `SettingsDraft::settings(&self) -> &AppSettings`,
    `set_buffer_index(usize)`, `set_device(&str)` (empty → `None`), `set_export_mode(ExportMode)`,
    `set_export_format(ExportFormat)`, `set_target_lufs(f64)`, `set_ceiling_db(f64)`,
    `set_allow_third_party(bool)`, `set_light_theme(bool)`, `set_projects_dir(Option<PathBuf>)`;
    `is_changed(&self) -> bool`; `restart_needed(&self, running: &AppSettings) -> Vec<&'static str>`
    (any of `"audio buffer"`, `"audio device"`, `"third-party plugins"` whose draft value differs from the
    settings the app **started** with); `command(&self) -> Command` (`SetSettings`).
  - `DraftField::{Buffer, ExportMode, ExportFormat, TargetLufs, CeilingDb, ThirdParty, LightTheme}` and
    `DraftBinding::new(field: DraftField, draft: Rc<RefCell<SettingsDraft>>) -> Self` implementing `ParamBinding`
    (no commands, no gestures: it edits the draft; `begin_gesture`/`end_gesture` are no-ops).

- [ ] **Step 1: Write the failing tests**

`settings_draft.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_ui_kit::value::Normalized;

    fn draft() -> SettingsDraft { SettingsDraft::from(AppSettings::default()) }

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
        assert_eq!(d.restart_needed(&running), ["audio buffer", "audio device", "third-party plugins"]);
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

    fn binding(field: DraftField, d: &Rc<RefCell<SettingsDraft>>) -> DraftBinding { DraftBinding::new(field, d.clone()) }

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

        binding(DraftField::ThirdParty, &d).set_normalized(Normalized::new(1.0)).unwrap();
        assert!(d.borrow().settings().plugins.allow_third_party);
        binding(DraftField::LightTheme, &d).set_normalized(Normalized::new(1.0)).unwrap();
        assert!(d.borrow().settings().ui.light_theme);

        let mode = binding(DraftField::ExportMode, &d);
        mode.set_normalized(Normalized::new(1.0)).unwrap();
        assert_eq!(d.borrow().settings().export.mode, infamous_domain::ExportMode::Peak);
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
        let kind = |f| binding(f, &d).meta().kind.clone();
        assert!(matches!(kind(DraftField::Buffer), ParamKind::Choice(o) if o == ["64", "128", "256", "512", "1024", "2048"]));
        assert!(matches!(kind(DraftField::ExportMode), ParamKind::Choice(o) if o == ["Loudness", "Peak"]));
        assert!(matches!(kind(DraftField::ExportFormat), ParamKind::Choice(o) if o == ["32-bit float", "24-bit"]));
        assert!(matches!(kind(DraftField::ThirdParty), ParamKind::Toggle));
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features settings_draft` (FAIL: compile).

- [ ] **Step 3: Implement**

```rust
//! An editable copy of the settings and the bindings that edit it.

use std::cell::RefCell;
use std::rc::Rc;

use infamous_application::Command;
use infamous_domain::{AppSettings, ExportFormat, ExportMode};
use infamous_ui_kit::binding::{BindingError, ParamBinding, ParamKind, ParamMeta};
use infamous_ui_kit::value::{Normalized, ValueFormat, ValueRange};

/// The settings being edited.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsDraft {
    original: AppSettings,
    edited: AppSettings,
}

impl From<AppSettings> for SettingsDraft {
    fn from(settings: AppSettings) -> Self { Self { original: settings.clone(), edited: settings } }
}

impl SettingsDraft {
    /// The edited settings.
    pub fn settings(&self) -> &AppSettings { &self.edited }
    pub fn set_buffer_index(&mut self, index: usize) {
        if let Some(frames) = AppSettings::BUFFER_CHOICES.get(index) { self.edited.audio.buffer_frames = *frames; }
    }
    pub fn set_device(&mut self, name: &str) {
        let name = name.trim();
        self.edited.audio.device = (!name.is_empty()).then(|| name.to_owned());
    }
    pub fn set_export_mode(&mut self, mode: ExportMode) { self.edited.export.mode = mode; }
    pub fn set_export_format(&mut self, format: ExportFormat) { self.edited.export.format = format; }
    pub fn set_target_lufs(&mut self, value: f64) { self.edited.export.target_lufs = value; }
    pub fn set_ceiling_db(&mut self, value: f64) { self.edited.export.ceiling_db = value; }
    pub fn set_allow_third_party(&mut self, on: bool) { self.edited.plugins.allow_third_party = on; }
    pub fn set_light_theme(&mut self, on: bool) { self.edited.ui.light_theme = on; }
    pub fn set_projects_dir(&mut self, dir: Option<std::path::PathBuf>) { self.edited.projects_dir = dir; }
    /// Whether anything differs from what the draft started from.
    pub fn is_changed(&self) -> bool { self.edited != self.original }

    /// The settings that only apply after a restart and differ from those the app started with.
    pub fn restart_needed(&self, running: &AppSettings) -> Vec<&'static str> {
        let mut list = Vec::new();
        if self.edited.audio.buffer_frames != running.audio.buffer_frames { list.push("audio buffer"); }
        if self.edited.audio.device != running.audio.device { list.push("audio device"); }
        if self.edited.plugins.allow_third_party != running.plugins.allow_third_party { list.push("third-party plugins"); }
        list
    }

    /// `SetSettings` with the edited value.
    pub fn command(&self) -> Command { Command::SetSettings(Box::new(self.edited.clone())) }
}

/// Which setting a binding edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftField { Buffer, ExportMode, ExportFormat, TargetLufs, CeilingDb, ThirdParty, LightTheme }

/// A ui-kit parameter over one field of the draft.
pub struct DraftBinding {
    meta: ParamMeta,
    field: DraftField,
    draft: Rc<RefCell<SettingsDraft>>,
}

fn choices(list: &[&str]) -> Vec<String> { list.iter().map(|s| (*s).to_owned()).collect() }

fn meta_of(field: DraftField, current: &AppSettings) -> ParamMeta {
    let db = |min, max| ValueRange::linear(min, max).unwrap_or(ValueRange::UNIT);
    match field {
        DraftField::Buffer => {
            let names: Vec<String> = AppSettings::BUFFER_CHOICES.iter().map(u32::to_string).collect();
            let at = AppSettings::BUFFER_CHOICES.iter().position(|b| *b == current.audio.buffer_frames).unwrap_or(2);
            ParamMeta::choice("buffer", "Audio buffer (frames)", names, at).unwrap_or_else(|_| ParamMeta::toggle("buffer", "Audio buffer", false))
        }
        DraftField::ExportMode => ParamMeta::choice("export-mode", "Export finishing", choices(&["Loudness", "Peak"]), 0).unwrap_or_else(|_| ParamMeta::toggle("export-mode", "Export finishing", false)),
        DraftField::ExportFormat => ParamMeta::choice("export-format", "Export format", choices(&["32-bit float", "24-bit"]), 0).unwrap_or_else(|_| ParamMeta::toggle("export-format", "Export format", false)),
        DraftField::TargetLufs => ParamMeta::continuous("target-lufs", "Loudness target", db(-40.0, -6.0), -23.0, ValueFormat::Number { precision: 1, suffix: " LUFS".into() }),
        DraftField::CeilingDb => ParamMeta::continuous("ceiling", "True-peak ceiling", db(-12.0, 0.0), -1.0, ValueFormat::Db { precision: 1 }),
        DraftField::ThirdParty => ParamMeta::toggle("third-party", "Third-party plugins (experimental)", false),
        DraftField::LightTheme => ParamMeta::toggle("light-theme", "Light theme", false),
    }
}

impl DraftBinding {
    /// A binding for `field` of `draft`.
    pub fn new(field: DraftField, draft: Rc<RefCell<SettingsDraft>>) -> Self {
        let meta = meta_of(field, draft.borrow().settings());
        Self { meta, field, draft }
    }

    fn option_count(&self) -> usize {
        match &self.meta.kind { ParamKind::Choice(options) => options.len(), _ => 1 }
    }

    fn index_of(&self, value: Normalized) -> usize {
        let last = self.option_count().saturating_sub(1);
        (value.get() * last as f32).round() as usize
    }
}

impl ParamBinding for DraftBinding {
    fn meta(&self) -> &ParamMeta { &self.meta }

    fn normalized(&self) -> Normalized {
        let d = self.draft.borrow();
        let s = d.settings();
        let last = self.option_count().saturating_sub(1).max(1) as f32;
        match self.field {
            DraftField::Buffer => {
                let at = AppSettings::BUFFER_CHOICES.iter().position(|b| *b == s.audio.buffer_frames).unwrap_or(2);
                Normalized::new(at as f32 / last)
            }
            DraftField::ExportMode => Normalized::new(if s.export.mode == ExportMode::Peak { 1.0 } else { 0.0 }),
            DraftField::ExportFormat => Normalized::new(if s.export.format == ExportFormat::Pcm24 { 1.0 } else { 0.0 }),
            DraftField::TargetLufs => self.meta.range.to_normalized(s.export.target_lufs as f32),
            DraftField::CeilingDb => self.meta.range.to_normalized(s.export.ceiling_db as f32),
            DraftField::ThirdParty => Normalized::new(f32::from(u8::from(s.plugins.allow_third_party))),
            DraftField::LightTheme => Normalized::new(f32::from(u8::from(s.ui.light_theme))),
        }
    }

    fn begin_gesture(&self) -> Result<(), BindingError> { Ok(()) }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let on = value.get() >= 0.5;
        let index = self.index_of(value);
        let plain = f64::from(self.meta.range.to_plain(value));
        let mut d = self.draft.borrow_mut();
        match self.field {
            DraftField::Buffer => d.set_buffer_index(index),
            DraftField::ExportMode => d.set_export_mode(if on { ExportMode::Peak } else { ExportMode::Loudness }),
            DraftField::ExportFormat => d.set_export_format(if on { ExportFormat::Pcm24 } else { ExportFormat::Float32 }),
            DraftField::TargetLufs => d.set_target_lufs(plain),
            DraftField::CeilingDb => d.set_ceiling_db(plain),
            DraftField::ThirdParty => d.set_allow_third_party(on),
            DraftField::LightTheme => d.set_light_theme(on),
        }
        Ok(())
    }

    fn end_gesture(&self) -> Result<(), BindingError> { Ok(()) }
}
```

Note `ValueRange::linear(…).unwrap_or(ValueRange::UNIT)` in `meta_of` for the two choice fields never
reaches the range; `to_plain` is only used for the sliders. Run:
`cargo test -p infamous-desktop --no-default-features settings_draft` — Expected: 7 passed. (Float
comparisons: `-40 + 1.0*34` is exactly `-6`; if `to_plain` rounds, compare with a tolerance and keep the
asserts' intent.)

- [ ] **Step 4: The screen (gui)**

`ui/settings.rs`, `Screen::Settings` panel built from a `Rc<RefCell<SettingsDraft>>` created from
`model.settings` each time the screen opens, using `gui::panel`/`gui::column` and the widgets with
`Controller::new(Rc::new(DraftBinding::new(field, draft.clone())))`: sections **Audio** (buffer
`Selector`; device `Textbox` with the placeholder "System default"), **Export** (mode `Selector`, format
`Selector`, `labeled_slider` for target and ceiling), **Plugins** (third-party `Toggle` with the warning
text "Third-party plugins can crash the app. They are scanned in a separate process."), **Appearance**
(light theme `Toggle`; on change also `cx.emit(ThemeEvent::Select(...))` for instant effect), **Projects**
(folder chooser for the default location). A footer shows `restart_needed(&started_with)` as "Takes effect
after restart: audio buffer, …" when non-empty. Buttons: "Apply" (`ui.send(draft.command())`, then close;
warnings from `SettingsChanged` land on the status line), "Cancel" (and revert the instant theme change).
`started_with` is `Runtime.settings` captured at launch (stored in `Ui`).

- [ ] **Step 5: Smoke and walkthrough**

Smoke exit 0. By hand: toggle Light theme → the window switches immediately; Apply with a new buffer →
the footer lists "audio buffer", the file `settings.toml` contains the value, and a restart uses it;
edit `settings.toml` by hand to `buffer_frames = 7` → the app starts, shows the warning, uses 256.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): settings screen with immediate theme switch and restart notices"
```
