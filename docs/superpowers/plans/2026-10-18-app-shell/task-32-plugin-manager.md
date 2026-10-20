# Task 32 — Plugin manager screen

> Task 32 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) and
> `api-inventory.md` first.
>
> **Depends on:** Task 28 · **Can run in parallel with:** 29, 30, 35 · **Shared files (append conflicts possible):** desktop hot spots (lib.rs, ui/mod.rs, ui/state.rs, ui/toolbar.rs, shortcuts.rs, assets/shell.css)

The screen that lets users install, uninstall, enable and disable plugins (the overview's "Enable and
disable exist from M1"), on top of the existing `PluginCatalog` commands. A modal panel inside the
window, opened from the toolbar (`UiAction::OpenPlugins`); opening it sends `ListPlugins`, the rescan
button sends `RescanPlugins`.

State machine per plugin (sub-project 2, `PluginStatus`):

| Status | Shown as | Actions (in order) |
|---|---|---|
| `Available` | "Not installed" | Install |
| `Disabled` | "Installed, off" | Enable, Uninstall |
| `Enabled` | "On" | Disable, Uninstall |
| `Broken { reason }` | "Broken" + the reason | Uninstall |
| `NeedsConfirmation` | "Was active during a crash" | Enable anyway, Uninstall |

Uninstalling a plugin that open-project slots use needs a second click and says where it is used: the
slots stay in the project as pass-through placeholders with their state (sub-project 2 D4), so nothing
is lost, but the user should know. Third-party plugins (origin `ThirdParty`) are marked "experimental";
the catalog only lists them when the setting allows it, so the screen needs no extra rule.

**Files:**
- Create: `apps/desktop/src/plugin_rows.rs` (headless), `apps/desktop/src/ui/plugins.rs` (gui)
- Modify: `apps/desktop/src/{lib.rs,shortcuts.rs}`, `apps/desktop/src/ui/{mod.rs,toolbar.rs}`, `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: `AppModel.plugins`, `AppModel.stems`/`master` slot lists (Task 26), `PluginInfo`, `PluginStatus`,
  `PluginOrigin`, plugin commands (sub-project 2).
- Produces (`infamous_desktop::plugin_rows`):
  - `PluginAction::{Install, Uninstall, Enable, Disable, EnableAnyway}` with `label(self) -> &'static str` and
    `command(self, id: &PluginId) -> Command`.
  - `PluginRow { pub id: PluginId, pub name: String, pub vendor: String, pub version: String, pub origin_label: &'static str, pub status_text: String, pub reason: Option<String>, pub actions: Vec<PluginAction>, pub used_in: Vec<String> }`.
  - `plugin_rows(model: &AppModel) -> Vec<PluginRow>` (sorted: first-party before third-party, then by name).
  - `needs_confirmation(row: &PluginRow, action: PluginAction) -> Option<String>`: `Some(message)` only for
    `Uninstall` of a row with a non-empty `used_in`.

- [ ] **Step 1: Write the failing tests**

`plugin_rows.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{Event, PluginInfo, PluginOrigin, PluginStatus};
    use infamous_domain::{ChainSection, ChainTarget, EffectKind, Project, ProjectName, StemSource};
    use infamous_units::SampleRate;
    use std::path::PathBuf;

    fn info(id: &str, name: &str, origin: PluginOrigin, status: PluginStatus) -> PluginInfo {
        PluginInfo { id: PluginId(id.into()), name: name.into(), vendor: "Hai-Fai".into(), version: "0.11.0".into(), description: None, features: vec![], origin, status, update_available: None }
    }

    fn model(plugins: Vec<PluginInfo>) -> AppModel {
        let mut m = AppModel::new(Default::default());
        m.apply(&Event::PluginsListed(plugins));
        m
    }

    fn actions(status: PluginStatus) -> Vec<PluginAction> {
        plugin_rows(&model(vec![info("a", "A", PluginOrigin::FirstParty, status)])).remove(0).actions
    }

    #[test]
    fn each_status_offers_its_actions() {
        use PluginAction::*;
        assert_eq!(actions(PluginStatus::Available), [Install]);
        assert_eq!(actions(PluginStatus::Disabled), [Enable, Uninstall]);
        assert_eq!(actions(PluginStatus::Enabled), [Disable, Uninstall]);
        assert_eq!(actions(PluginStatus::Broken { reason: "hash mismatch".into() }), [Uninstall]);
        assert_eq!(actions(PluginStatus::NeedsConfirmation), [EnableAnyway, Uninstall]);
    }

    #[test]
    fn actions_become_the_catalog_commands() {
        let id = PluginId("a".into());
        assert_eq!(PluginAction::Install.command(&id), Command::InstallPlugin(id.clone()));
        assert_eq!(PluginAction::Uninstall.command(&id), Command::UninstallPlugin(id.clone()));
        assert_eq!(PluginAction::Enable.command(&id), Command::SetPluginEnabled { id: id.clone(), enabled: true });
        assert_eq!(PluginAction::EnableAnyway.command(&id), Command::SetPluginEnabled { id: id.clone(), enabled: true });
        assert_eq!(PluginAction::Disable.command(&id), Command::SetPluginEnabled { id, enabled: false });
    }

    #[test]
    fn rows_say_who_made_the_plugin_and_why_it_is_broken() {
        let rows = plugin_rows(&model(vec![
            info("t", "Third", PluginOrigin::ThirdParty, PluginStatus::Disabled),
            info("b", "Bad", PluginOrigin::FirstParty, PluginStatus::Broken { reason: "hash mismatch".into() }),
            info("a", "Alpha", PluginOrigin::FirstParty, PluginStatus::Enabled),
        ]));
        assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Alpha", "Bad", "Third"]);
        assert_eq!(rows[0].origin_label, "Built in");
        assert_eq!(rows[2].origin_label, "Third party (experimental)");
        assert_eq!(rows[1].status_text, "Broken");
        assert_eq!(rows[1].reason.as_deref(), Some("hash mismatch"));
        assert_eq!(rows[0].status_text, "On");
    }

    #[test]
    fn uninstalling_a_used_plugin_asks_first_and_names_the_places() {
        let mut p = Project::new(ProjectName::new("S").unwrap(), SampleRate(48_000));
        let s = p.add_stem("kick".into(), StemSource::default()).unwrap();
        p.add_slot(ChainTarget::Stem(s, ChainSection::Insert), EffectKind("clap:a".into()), None).unwrap();
        p.add_slot(ChainTarget::Master, EffectKind("clap:a".into()), None).unwrap();
        let mut m = model(vec![info("a", "Alpha", PluginOrigin::FirstParty, PluginStatus::Enabled), info("b", "Beta", PluginOrigin::FirstParty, PluginStatus::Enabled)]);
        m.apply(&Event::ProjectOpened { project: Box::new(p), path: PathBuf::from("/m"), read_only: false });
        let rows = plugin_rows(&m);
        assert_eq!(rows[0].used_in, ["kick", "Master"]);
        let message = needs_confirmation(&rows[0], PluginAction::Uninstall).unwrap();
        assert!(message.contains("kick") && message.contains("Master") && message.contains("pass"), "{message}");
        assert_eq!(needs_confirmation(&rows[0], PluginAction::Disable), None);
        assert_eq!(needs_confirmation(&rows[1], PluginAction::Uninstall), None, "unused plugins uninstall at once");
    }

    #[test]
    fn no_plugins_gives_no_rows() {
        assert!(plugin_rows(&model(vec![])).is_empty());
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features plugin_rows` (FAIL: compile).

- [ ] **Step 3: Implement**

```rust
//! What the plugin manager lists and which buttons each row gets.

use infamous_application::{Command, PluginOrigin, PluginStatus};
use infamous_domain::PluginId;

use crate::model::{AppModel, SlotView};

/// A button on a plugin row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginAction { Install, Uninstall, Enable, Disable, EnableAnyway }

impl PluginAction {
    /// The button text.
    pub fn label(self) -> &'static str {
        match self {
            Self::Install => "Install",
            Self::Uninstall => "Uninstall",
            Self::Enable => "Enable",
            Self::Disable => "Disable",
            Self::EnableAnyway => "Enable anyway",
        }
    }

    /// The catalog command.
    pub fn command(self, id: &PluginId) -> Command {
        match self {
            Self::Install => Command::InstallPlugin(id.clone()),
            Self::Uninstall => Command::UninstallPlugin(id.clone()),
            Self::Enable | Self::EnableAnyway => Command::SetPluginEnabled { id: id.clone(), enabled: true },
            Self::Disable => Command::SetPluginEnabled { id: id.clone(), enabled: false },
        }
    }
}

/// One plugin as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRow {
    pub id: PluginId,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub origin_label: &'static str,
    pub status_text: String,
    pub reason: Option<String>,
    pub actions: Vec<PluginAction>,
    /// Stems (by name) and `Master` whose chains use the plugin.
    pub used_in: Vec<String>,
}

fn uses(slots: &[SlotView], id: &PluginId) -> bool {
    let kind = format!("clap:{}", id.0);
    slots.iter().any(|s| s.kind == kind)
}

fn used_in(model: &AppModel, id: &PluginId) -> Vec<String> {
    let mut places: Vec<String> = model
        .stems
        .iter()
        .filter(|s| uses(&s.input_slots, id) || uses(&s.insert_slots, id))
        .map(|s| s.name.clone())
        .collect();
    if uses(&model.master.slots, id) {
        places.push("Master".into());
    }
    places
}

/// Rows for every known plugin, built-in first, then by name.
pub fn plugin_rows(model: &AppModel) -> Vec<PluginRow> {
    let mut rows: Vec<(bool, PluginRow)> = model
        .plugins
        .iter()
        .map(|p| {
            let (status_text, reason, actions) = match &p.status {
                PluginStatus::Available => ("Not installed".to_owned(), None, vec![PluginAction::Install]),
                PluginStatus::Disabled => ("Installed, off".to_owned(), None, vec![PluginAction::Enable, PluginAction::Uninstall]),
                PluginStatus::Enabled => ("On".to_owned(), None, vec![PluginAction::Disable, PluginAction::Uninstall]),
                PluginStatus::Broken { reason } => ("Broken".to_owned(), Some(reason.clone()), vec![PluginAction::Uninstall]),
                PluginStatus::NeedsConfirmation => ("Was active during a crash".to_owned(), None, vec![PluginAction::EnableAnyway, PluginAction::Uninstall]),
            };
            let third = p.origin == PluginOrigin::ThirdParty;
            (third, PluginRow {
                id: p.id.clone(),
                name: p.name.clone(),
                vendor: p.vendor.clone(),
                version: p.version.clone(),
                origin_label: if third { "Third party (experimental)" } else { "Built in" },
                status_text,
                reason,
                actions,
                used_in: used_in(model, &p.id),
            })
        })
        .collect();
    rows.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
    rows.into_iter().map(|(_, row)| row).collect()
}

/// A confirmation message when `action` on `row` loses something the user may care about.
pub fn needs_confirmation(row: &PluginRow, action: PluginAction) -> Option<String> {
    (action == PluginAction::Uninstall && !row.used_in.is_empty()).then(|| {
        format!(
            "{} is used in {}. The effects stay in the project as pass-through slots and keep their settings; install it again to hear them.",
            row.name,
            row.used_in.join(", ")
        )
    })
}
```

Run: `cargo test -p infamous-desktop --no-default-features plugin_rows` — Expected: 5 passed.

- [ ] **Step 4: The screen (gui)**

`ui/plugins.rs`: a modal `gui::panel(cx, "Plugins", …)` shown while `ui_state.screen == Screen::Plugins`
(a `Signal<Screen>` owned by the root; `Screen::{None, Plugins, Settings, NewProject, OpenProject,
Legacy, ConfirmUnsaved, Recovery}` is defined in `ui/mod.rs` now and extended by Tasks 33–35). Contents:
a header row with "Rescan" (`RescanPlugins`) and "Close"; per `PluginRow` a `gui::row` with name,
vendor/version, `origin_label`, `status_text` (+ the `reason` in a second line with class `error`),
and one `Button` per action: `on_press` → if `needs_confirmation(...)` is `Some(msg)` set the row's
`confirming` signal (the button turns into "Really uninstall?" with the message beneath; a second press
runs the command) else `ui.send(action.command(&id))`. After any plugin command the status events
already update the model (`PluginInstalled` etc. are *notifications*; follow each success with
`ui.send(Command::ListPlugins)` so the list reflects the catalog's new statuses). A footer note: "Third-party
plugins can crash the app; they are scanned in a separate process." shown only when
`model.settings.plugins.allow_third_party`.

Open the screen from the toolbar button and `UiAction::OpenPlugins`; on open send `ListPlugins` once.

- [ ] **Step 5: Smoke and visual check**

Smoke exit 0. By hand with the packaged compressor: Available → Install → Enable → it appears in the
rack's "+ Compressor" list; Disable → it disappears there and existing slots show "missing"; Uninstall
of a used plugin asks first.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): plugin manager with install, enable and safe uninstall"
```
