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
- Modify: `apps/desktop/src/{lib.rs,shortcuts.rs}`, `apps/desktop/src/ui/{mod.rs,state.rs}`, `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: `AppSettings`, `ExportMode`, `ExportFormat` (Task 5), `Command::SetSettings`, ui-kit `ParamBinding`,
  `ParamMeta`, `ValueRange`, `ValueFormat`, `Selector`, `Toggle`, `labeled_slider`, `ThemeEvent`.
- Produces (`infamous_desktop::settings_draft`):
  - `SettingsDraft::from(AppSettings)`, `SettingsDraft::settings(&self) -> &AppSettings`,
    `SettingsDraft::original(&self) -> &AppSettings`,
    `set_buffer_index(usize)`, `set_device(&str)` (empty → `None`), `set_export_mode(ExportMode)`,
    `set_export_format(ExportFormat)`, `set_target_lufs(f64)`, `set_ceiling_db(f64)`,
    `set_allow_third_party(bool)`, `set_light_theme(bool)`, `set_projects_dir(Option<PathBuf>)`;
    `is_changed(&self) -> bool`; `restart_needed(&self, running: &AppSettings) -> Vec<&'static str>`
    (any of `"audio buffer"`, `"audio device"`, `"third-party plugins"` whose draft value differs from the
    settings the app **started** with); `command(&self) -> Command` (`SetSettings`);
    `restart_notice(draft: &SettingsDraft, running: &AppSettings) -> String` (the line the screen shows).
  - `DraftField::{Buffer, ExportMode, ExportFormat, TargetLufs, CeilingDb, ThirdParty, LightTheme}` and
    `DraftBinding::new(field: DraftField, draft: Rc<RefCell<SettingsDraft>>) -> Result<Self, MetaError>`
    implementing `ParamBinding` (no commands, no gestures: it edits the draft;
    `begin_gesture`/`end_gesture` are no-ops).

  **DEVIATION** — `DraftBinding::new` returns a `Result`: the ui-kit has **no infallible `ParamMeta`
  constructor** (all four of them return `Result<ParamMeta, MetaError>`), and the workspace lints deny
  `unwrap`/`expect` outside tests, so a binding that builds its own metadata cannot be infallible. The
  view handles the error the way `ui/widgets.rs` does: it logs it and leaves the control out.

  **DEVIATION** — the binding keeps an **optimistic copy** of the value it wrote. The ui-kit's
  read-your-writes contract (`binding::conformance::check`) writes `0.25` and expects the binding to
  report `0.25` back; a choice maps a position to an *index* and back, which loses the value, so the
  written value is kept next to the plain value it stands for. When the draft moves on, the draft's own
  value is the truth again.

- [ ] **Step 1: Write the failing tests**

`settings_draft.rs`, tests only:

```rust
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
        let kind = |f| binding(f, &d).meta().kind().clone();
        assert!(matches!(kind(DraftField::Buffer), ParamKind::Choice(o) if o == ["64", "128", "256", "512", "1024", "2048"]));
        assert!(matches!(kind(DraftField::ExportMode), ParamKind::Choice(o) if o == ["Loudness", "Peak"]));
        assert!(matches!(kind(DraftField::ExportFormat), ParamKind::Choice(o) if o == ["32-bit float", "24-bit"]));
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
```

  **DEVIATION** — `meta().kind()`, not `meta().kind`: `ParamMeta`'s fields are private, so the
  accessor is the only way to read the kind (the task's snippet would not compile).

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features settings_draft` (FAIL: compile).

- [ ] **Step 3: Implement**

`apps/desktop/src/settings_draft.rs` (the whole file; the tests are the ones above):

```rust
//! An editable copy of the settings and the bindings that edit it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use infamous_application::Command;
use infamous_domain::{AppSettings, ExportFormat, ExportMode};
use infamous_ui_kit::binding::{BindingError, MetaError, ParamBinding, ParamKind, ParamMeta};
use infamous_ui_kit::value::{Normalized, ValueFormat, ValueRange};

/// The settings being edited.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsDraft {
    original: AppSettings,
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
    pub fn settings(&self) -> &AppSettings {
        &self.edited
    }
    pub fn original(&self) -> &AppSettings {
        &self.original
    }
    pub fn set_buffer_index(&mut self, index: usize) {
        if let Some(frames) = AppSettings::BUFFER_CHOICES.get(index) {
            self.edited.audio.buffer_frames = *frames;
        }
    }
    pub fn set_device(&mut self, name: &str) {
        let name = name.trim();
        self.edited.audio.device = (!name.is_empty()).then(|| name.to_owned());
    }
    pub fn set_export_mode(&mut self, mode: ExportMode) {
        self.edited.export.mode = mode;
    }
    pub fn set_export_format(&mut self, format: ExportFormat) {
        self.edited.export.format = format;
    }
    pub fn set_target_lufs(&mut self, value: f64) {
        self.edited.export.target_lufs = value;
    }
    pub fn set_ceiling_db(&mut self, value: f64) {
        self.edited.export.ceiling_db = value;
    }
    pub fn set_allow_third_party(&mut self, on: bool) {
        self.edited.plugins.allow_third_party = on;
    }
    pub fn set_light_theme(&mut self, on: bool) {
        self.edited.ui.light_theme = on;
    }
    pub fn set_projects_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.edited.projects_dir = dir;
    }
    pub fn is_changed(&self) -> bool {
        self.edited != self.original
    }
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
    pub fn command(&self) -> Command {
        Command::SetSettings(Box::new(self.edited.clone()))
    }
}

/// The line the settings screen shows when a setting only takes effect at the next start.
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
    Buffer,
    ExportMode,
    ExportFormat,
    TargetLufs,
    CeilingDb,
    ThirdParty,
    LightTheme,
}

/// A ui-kit parameter over one field of the draft.
pub struct DraftBinding {
    meta: ParamMeta,
    field: DraftField,
    draft: Rc<RefCell<SettingsDraft>>,
    /// The value written last and the plain value it stands for.
    optimistic: Cell<Option<(Normalized, f64)>>,
}
```

The rest of the file is the metadata of the fields (`meta_of`: the buffer and the two export choices,
the two sliders over `ValueRange::linear(-40.0, -6.0)` and `ValueRange::linear(-12.0, 0.0)`, the two
toggles), `plain_of`/`normalized_of` (the field's plain value and its normalised position) and the
`ParamBinding` implementation:

```rust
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
            DraftField::ExportMode => {
                draft.set_export_mode(if on { ExportMode::Peak } else { ExportMode::Loudness })
            }
            DraftField::ExportFormat => {
                draft.set_export_format(if on { ExportFormat::Pcm24 } else { ExportFormat::Float32 })
            }
            DraftField::TargetLufs => {
                draft.set_target_lufs(f64::from(self.meta.range().to_plain(value)))
            }
            DraftField::CeilingDb => draft.set_ceiling_db(f64::from(self.meta.range().to_plain(value))),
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
```

Run: `cargo test -p infamous-desktop --no-default-features settings_draft` — Expected: 10 passed
(the seven of the task plus the contract, the valid-settings and the trimmed-name tests).

- [ ] **Step 4: The screen (gui)**

`ui/settings.rs` is a **modal panel over the shell**, the same pattern as `ui/plugins.rs`: a scrim
(`Element`, absolute, `display` bound to a `Memo` of the screen) and a layer (`gui::row` with
`gui::column` inside) that are children of the window's root, and a `Binding::new(cx, signals.screen, …)`
that builds the panel when the screen says so and takes it away when it does not.

**The draft lives in the `Ui` handle** (`ui/state.rs`), not in the view: the panel is built by a
Vizia callback, which may not hold the `Ui` (it keeps an `Rc`), so the window carries every action
out. `Ui` therefore gained:

- `started_with: AppSettings` — the settings the app **started** with (captured when the `Ui` is
  built); what a setting that only takes effect at a restart is compared with.
- `draft: Rc<RefCell<Option<Rc<RefCell<SettingsDraft>>>>>` — the draft being edited.
- `theme_light: Rc<Cell<bool>>` and `theme_at_open: Rc<Cell<bool>>` — the theme the window shows and
  the one it showed when the screen opened (Cancel goes back to it).
- `begin_settings() -> Rc<RefCell<SettingsDraft>>` (a fresh draft from the model's settings),
  `settings_draft()`, `end_settings()`, `theme_light()`, `set_theme_light()`, `theme_at_open()` and
  `settings_view() -> SettingsView` (the restart notice and the projects folder).

`Signals` gained `settings: Signal<SettingsView>`; the heartbeat writes it, so the panel's texts follow
the draft without the panel holding it.

The panel itself: the title, the sections in a `ScrollView` (there are more of them than fit on a small
window), the note about the restart and the two buttons.

- **Audio**: the buffer as a `Selector` (`< 256 >`, six options), the device as a `Textbox` with the
  placeholder "System default" (its `on_edit` sends `ShellEvent::DeviceName` to the window, which
  puts the name in the draft; an empty name means the system default).
- **Export**: the mode and the format as `Selector`s, the loudness target and the true-peak ceiling
  as `labeled_slider`s (side by side: the panel is a dialog, not a page).
- **Plugins**: the third-party `Toggle` and the warning "Third-party plugins can crash the app. They
  are scanned in a separate process."
- **Appearance**: the light theme `Toggle`. **It takes effect at once**: the toggle drives a
  `ThemeBinding` (a `ParamBinding` that edits the draft and writes a `Signal<bool>`), and a
  `Binding::new(cx, light, …)` watches that signal and emits `gui::ThemeEvent::Select(ThemeId::Light |
  ThemeId::Dark)` — the ui-kit's theme manager puts the class on the window's root, so the window turns
  light at once. The window's `Root` model hears the same event and remembers the theme.
- **Projects**: a "Choose folder…" button (`ShellEvent::ChooseProjectsFolder`; the window asks the
  dialog and puts the folder in the draft) and the folder the chooser returned.
- The footer shows `restart_notice(&draft, &started_with)` — "Takes effect after restart: audio buffer,
  …" — when it is not empty.
- **Apply** sends `ShellEvent::ApplySettings`: the window sends `draft.command()` (`SetSettings`) and
  closes the screen; the warnings of `Event::SettingsChanged` land on the status line. **Cancel** sends
  `ShellEvent::CancelSettings`: the window throws the draft away, puts the theme back and closes the
  screen.

`ui/mod.rs` gained the four `ShellEvent`s and the `UiAction::OpenSettings` arm (the screen opens
instead of the old "not available yet" line). `shortcuts.rs` gained **Ctrl+,** for the settings screen,
so that it can be opened without the mouse; `ui/mod.rs` maps `Code::Comma` to it.

**DEVIATION** — the command line's `--light` now sets the stored `ui.light_theme` (the way
`--allow-third-party` already sets `plugins.allow_third_party`), so that the model, the draft and the
window agree on the theme and the switch shows what the user sees.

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
