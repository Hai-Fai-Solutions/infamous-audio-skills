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
- Modify: `apps/desktop/src/lib.rs`, `apps/desktop/src/ui/{mod.rs,state.rs}`, `apps/desktop/assets/shell.css`
- Modify: `crates/application/src/plugin_ports.rs` (the rendering of a status and an origin),
  `crates/adapters/mcp/src/tools.rs` (it uses that rendering)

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
  - `PluginConfirm { pub id: PluginId, pub action: PluginAction, pub message: String }`,
    `PluginClick::{Run(Command), Ask(PluginConfirm)}` and
    `plugin_click(row: &PluginRow, action: PluginAction, pending: Option<&PluginConfirm>) -> PluginClick`:
    the **first** click on the uninstall of a used plugin asks, the **second** one does it. The rule is
    plain data, so it is tested without a window.
- Produces (`infamous_application`): `PluginStatus::{code, label}` and `PluginOrigin::{code, label}`.
  `code()` is the machine spelling the MCP tool layer already used (`"available"`, `"first_party"`, …) and
  `label()` is the prose the desktop shows (`"Not installed"`, `"Built in"`, …). Both live next to the type,
  so there is **one** rendering of a status in the workspace and not a third spelling.

**DEVIATION (the plan was wrong)** — the `Screen` enum did **not** exist: `ui/mod.rs` had no screen at all.
It is created here with the variants the plan names (`None`, `Plugins`, `Settings`, `NewProject`,
`OpenProject`, `Legacy`, `ConfirmUnsaved`, `Recovery`); only `Plugins` is wired in this task, the others
come with the tasks that own them.

**DEVIATION (the plan was wrong)** — the file list names `apps/desktop/src/shortcuts.rs` and
`apps/desktop/src/ui/toolbar.rs`, but neither needs a change: the toolbar's "Plugins" button already sends
`UiAction::OpenPlugins`, and the spec binds no chord for the plugin manager (section 4 of the spec lists
the keys there are).

- [ ] **Step 1: Write the failing tests**

`plugin_rows.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{Command, Event, PluginInfo, PluginOrigin, PluginStatus};
    use infamous_domain::{
        ChainSection, ChainTarget, EffectKind, PluginId, Project, ProjectName, StemSource,
    };
    use infamous_units::SampleRate;
    use std::path::PathBuf;

    fn info(id: &str, name: &str, origin: PluginOrigin, status: PluginStatus) -> PluginInfo {
        PluginInfo {
            id: PluginId(id.into()),
            name: name.into(),
            vendor: "Hai-Fai".into(),
            version: "0.11.0".into(),
            description: None,
            features: vec![],
            origin,
            status,
            update_available: None,
        }
    }

    fn model(plugins: Vec<PluginInfo>) -> AppModel {
        let mut m = AppModel::new(Default::default());
        m.apply(&Event::PluginsListed(plugins));
        m
    }

    fn actions(status: PluginStatus) -> Vec<PluginAction> {
        plugin_rows(&model(vec![info(
            "a",
            "A",
            PluginOrigin::FirstParty,
            status,
        )]))
        .remove(0)
        .actions
    }

    #[test]
    fn each_status_offers_its_actions() {
        use PluginAction::*;
        assert_eq!(actions(PluginStatus::Available), [Install]);
        assert_eq!(actions(PluginStatus::Disabled), [Enable, Uninstall]);
        assert_eq!(actions(PluginStatus::Enabled), [Disable, Uninstall]);
        assert_eq!(
            actions(PluginStatus::Broken {
                reason: "hash mismatch".into()
            }),
            [Uninstall]
        );
        assert_eq!(
            actions(PluginStatus::NeedsConfirmation),
            [EnableAnyway, Uninstall]
        );
    }

    #[test]
    fn actions_become_the_catalog_commands() {
        let id = PluginId("a".into());
        assert_eq!(
            PluginAction::Install.command(&id),
            Command::InstallPlugin(id.clone())
        );
        assert_eq!(
            PluginAction::Uninstall.command(&id),
            Command::UninstallPlugin(id.clone())
        );
        assert_eq!(
            PluginAction::Enable.command(&id),
            Command::SetPluginEnabled {
                id: id.clone(),
                enabled: true
            }
        );
        assert_eq!(
            PluginAction::EnableAnyway.command(&id),
            Command::SetPluginEnabled {
                id: id.clone(),
                enabled: true
            }
        );
        assert_eq!(
            PluginAction::Disable.command(&id),
            Command::SetPluginEnabled { id, enabled: false }
        );
    }

    #[test]
    fn rows_say_who_made_the_plugin_and_why_it_is_broken() {
        let rows = plugin_rows(&model(vec![
            info(
                "t",
                "Third",
                PluginOrigin::ThirdParty,
                PluginStatus::Disabled,
            ),
            info(
                "b",
                "Bad",
                PluginOrigin::FirstParty,
                PluginStatus::Broken {
                    reason: "hash mismatch".into(),
                },
            ),
            info(
                "a",
                "Alpha",
                PluginOrigin::FirstParty,
                PluginStatus::Enabled,
            ),
        ]));
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["Alpha", "Bad", "Third"]
        );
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
        p.add_slot(
            ChainTarget::Stem(s, ChainSection::Insert),
            EffectKind("clap:a".into()),
            None,
        )
        .unwrap();
        p.add_slot(ChainTarget::Master, EffectKind("clap:a".into()), None)
            .unwrap();
        let mut m = model(vec![
            info(
                "a",
                "Alpha",
                PluginOrigin::FirstParty,
                PluginStatus::Enabled,
            ),
            info("b", "Beta", PluginOrigin::FirstParty, PluginStatus::Enabled),
        ]);
        m.apply(&Event::ProjectOpened {
            project: Box::new(p),
            path: PathBuf::from("/m"),
            read_only: false,
        });
        let rows = plugin_rows(&m);
        assert_eq!(rows[0].used_in, ["kick", "Master"]);
        let message = needs_confirmation(&rows[0], PluginAction::Uninstall).unwrap();
        assert!(
            message.contains("kick") && message.contains("Master") && message.contains("pass"),
            "{message}"
        );
        assert_eq!(needs_confirmation(&rows[0], PluginAction::Disable), None);
        assert_eq!(
            needs_confirmation(&rows[1], PluginAction::Uninstall),
            None,
            "unused plugins uninstall at once"
        );
    }

    #[test]
    fn no_plugins_gives_no_rows() {
        assert!(plugin_rows(&model(vec![])).is_empty());
    }

    /// The first click on the uninstall of a used plugin asks; the second one does it.
    #[test]
    fn the_first_click_asks_and_the_second_one_does_it() {
        let mut p = Project::new(ProjectName::new("S").unwrap(), SampleRate(48_000));
        let s = p.add_stem("kick".into(), StemSource::default()).unwrap();
        p.add_slot(
            ChainTarget::Stem(s, ChainSection::Insert),
            EffectKind("clap:a".into()),
            None,
        )
        .unwrap();
        let mut m = model(vec![info(
            "a",
            "Alpha",
            PluginOrigin::FirstParty,
            PluginStatus::Enabled,
        )]);
        m.apply(&Event::ProjectOpened {
            project: Box::new(p),
            path: PathBuf::from("/m"),
            read_only: false,
        });
        let rows = plugin_rows(&m);
        let row = &rows[0];
        // The first click asks.
        let PluginClick::Ask(confirm) = plugin_click(row, PluginAction::Uninstall, None) else {
            panic!("the first click must ask");
        };
        assert_eq!(confirm.id, row.id);
        assert_eq!(confirm.action, PluginAction::Uninstall);
        assert!(confirm.message.contains("kick"), "{}", confirm.message);
        // The second click does it.
        assert_eq!(
            plugin_click(row, PluginAction::Uninstall, Some(&confirm)),
            PluginClick::Run(Command::UninstallPlugin(row.id.clone()))
        );
        // Another button of the same row is not waiting for a click.
        assert_eq!(
            plugin_click(row, PluginAction::Disable, Some(&confirm)),
            PluginClick::Run(Command::SetPluginEnabled {
                id: row.id.clone(),
                enabled: false
            })
        );
    }

    /// A plugin that nothing uses is removed at once.
    #[test]
    fn an_unused_plugin_is_removed_at_once() {
        let rows = plugin_rows(&model(vec![info(
            "a",
            "Alpha",
            PluginOrigin::FirstParty,
            PluginStatus::Enabled,
        )]));
        assert_eq!(
            plugin_click(&rows[0], PluginAction::Uninstall, None),
            PluginClick::Run(Command::UninstallPlugin(rows[0].id.clone()))
        );
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features plugin_rows` (FAIL: compile).

- [ ] **Step 3: Implement**

```rust
//! What the plugin manager lists and which buttons each row gets.
//!
//! The rules live here and not in the window: which buttons a plugin gets depends on
//! its life-cycle state, and what the user is told when a plugin is removed depends on
//! the slots that use it. Both are plain data, so they are tested without a window.

use infamous_application::{Command, PluginOrigin, PluginStatus};
use infamous_domain::{EffectKind, PluginId};

use crate::model::{AppModel, SlotView};

/// A button on a plugin row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginAction {
    /// Install a plugin that ships with the app but is not installed yet.
    Install,
    /// Remove an installed plugin.
    Uninstall,
    /// Switch an installed plugin on.
    Enable,
    /// Switch an installed plugin off.
    Disable,
    /// Switch a plugin on although it was active during a crash.
    EnableAnyway,
}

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
            Self::Enable | Self::EnableAnyway => Command::SetPluginEnabled {
                id: id.clone(),
                enabled: true,
            },
            Self::Disable => Command::SetPluginEnabled {
                id: id.clone(),
                enabled: false,
            },
        }
    }
}

/// One plugin as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRow {
    /// The plugin.
    pub id: PluginId,
    /// Its name.
    pub name: String,
    /// Who made it.
    pub vendor: String,
    /// Its version.
    pub version: String,
    /// Who made it, as a person reads it.
    pub origin_label: &'static str,
    /// Where it is in its life cycle, as a person reads it.
    pub status_text: String,
    /// Why it is broken, if it is.
    pub reason: Option<String>,
    /// The buttons the row gets, in the order they are shown.
    pub actions: Vec<PluginAction>,
    /// Stems (by name) and `Master` whose chains use the plugin.
    pub used_in: Vec<String>,
}

/// The action that waits for a second click, and what the user is told about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginConfirm {
    /// The plugin the action is about.
    pub id: PluginId,
    /// The action that waits.
    pub action: PluginAction,
    /// What the user is told before the action is carried out.
    pub message: String,
}

/// What the window does with a click on a button of a plugin row.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginClick {
    /// The command to carry out.
    Run(Command),
    /// The user has to confirm first; this is what the row shows.
    Ask(PluginConfirm),
}

/// The click's answer.
///
/// The first click on a button that loses something the user may care about asks; the
/// second click on the same button does it. `pending` is the confirmation that is
/// already waiting, if there is one.
pub fn plugin_click(
    row: &PluginRow,
    action: PluginAction,
    pending: Option<&PluginConfirm>,
) -> PluginClick {
    let asked = pending.is_some_and(|pending| pending.id == row.id && pending.action == action);
    match (needs_confirmation(row, action), asked) {
        (Some(message), false) => PluginClick::Ask(PluginConfirm {
            id: row.id.clone(),
            action,
            message,
        }),
        _ => PluginClick::Run(action.command(&row.id)),
    }
}

/// Whether a slot of the project uses the plugin.
fn uses(slots: &[SlotView], id: &PluginId) -> bool {
    let kind = EffectKind::clap(id).0;
    slots.iter().any(|slot| slot.kind == kind)
}

/// The stems and the master bus whose chains use the plugin.
fn used_in(model: &AppModel, id: &PluginId) -> Vec<String> {
    let mut places: Vec<String> = model
        .stems
        .iter()
        .filter(|stem| uses(&stem.input_slots, id) || uses(&stem.insert_slots, id))
        .map(|stem| stem.name.clone())
        .collect();
    if uses(&model.master.slots, id) {
        places.push("Master".into());
    }
    places
}

/// The buttons a plugin in this state gets, and what the row says about it.
fn state_of(status: &PluginStatus) -> (String, Option<String>, Vec<PluginAction>) {
    let (reason, actions) = match status {
        PluginStatus::Available => (None, vec![PluginAction::Install]),
        PluginStatus::Disabled => (None, vec![PluginAction::Enable, PluginAction::Uninstall]),
        PluginStatus::Enabled => (None, vec![PluginAction::Disable, PluginAction::Uninstall]),
        PluginStatus::Broken { reason } => (Some(reason.clone()), vec![PluginAction::Uninstall]),
        PluginStatus::NeedsConfirmation => (
            None,
            vec![PluginAction::EnableAnyway, PluginAction::Uninstall],
        ),
    };
    (status.label().to_owned(), reason, actions)
}

/// Rows for every known plugin, built-in first, then by name.
pub fn plugin_rows(model: &AppModel) -> Vec<PluginRow> {
    let mut rows: Vec<(bool, PluginRow)> = model
        .plugins
        .iter()
        .map(|plugin| {
            let (status_text, reason, actions) = state_of(&plugin.status);
            let third = plugin.origin == PluginOrigin::ThirdParty;
            (
                third,
                PluginRow {
                    id: plugin.id.clone(),
                    name: plugin.name.clone(),
                    vendor: plugin.vendor.clone(),
                    version: plugin.version.clone(),
                    origin_label: plugin.origin.label(),
                    status_text,
                    reason,
                    actions,
                    used_in: used_in(model, &plugin.id),
                },
            )
        })
        .collect();
    rows.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
    rows.into_iter().map(|(_, row)| row).collect()
}

/// A confirmation message when `action` on `row` loses something the user may care about.
///
/// Only removing a plugin that the open project uses asks: the slots stay in the project
/// as pass-through placeholders and keep their settings, so nothing is lost, but the
/// user has to know where the plugin was.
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

Run: `cargo test -p infamous-desktop --no-default-features plugin_rows` — Expected: 7 passed (the five
the plan names and the two that pin the two-click rule).

- [ ] **Step 4: The screen (gui)**

`ui/plugins.rs`: a **modal panel inside the window**, shown while `ui_state.screen == Screen::Plugins`
(a `Signal<Screen>` owned by the root; `Screen::{None, Plugins, Settings, NewProject, OpenProject,
Legacy, ConfirmUnsaved, Recovery}` is defined in `ui/mod.rs` now and extended by Tasks 33–35).

**Vizia has no modal primitive**, so the panel is assembled (the plan's "a `Binding` over a signal that
builds the panel over an absolutely positioned backdrop"):

- the **scrim** is an `Element` with `position-type: absolute` and `size: 1s` that covers the window, dims
  the shell and takes its clicks; it is shown only while the screen is `Plugins` (its `display` is bound to
  the screen);
- the **layer** is a second absolute element that centres the panel over the window: a row with
  `alignment: center` (the cross axis of a row is the vertical one) holds a column with `alignment: center`
  (the cross axis of a column is the horizontal one), and the panel sits in that column. The layer takes no
  click of its own (`pointer-events: none`; the panel sets `pointer-events: auto`), so the shell stays usable
  while the panel is closed;
- the **panel** is built by a `Binding` over the screen signal, so it exists only while the screen says so.

Both are children of the **window's root**, not of the shell column: an absolute element is sized against
its direct parent, so it has to be a child of the root to cover the whole window.

Contents: a header row with "Rescan" (`RescanPlugins`) and "Close"; per `PluginRow` a `gui::row` with name,
vendor/version, `origin_label`, `status_text` (+ the `reason` in a second line with class `error`),
and one `Button` per action: `on_press` → the window carries the action out (a Vizia callback may not hold
the `Ui`), which asks first when `needs_confirmation(...)` is `Some(msg)`: the row's `confirming` signal
(the button turns into "Really uninstall?" with the message beneath; a second press runs the command) else
`ui.send(action.command(&id))`. After any plugin command the status events
already update the model (`PluginInstalled` etc. are *notifications*; follow each success with
`ui.send(Command::ListPlugins)` so the list reflects the catalog's new statuses). A footer note: "Third-party
plugins can crash the app; they are scanned in a separate process." shown only when
`model.settings.plugins.allow_third_party`.

The rules live in `plugin_rows.rs` (`plugin_click`), so the two clicks are tested without a window.

Open the screen from the toolbar button and `UiAction::OpenPlugins`; on open send `ListPlugins` once.

- [ ] **Step 5: Smoke and visual check**

Smoke exit 0 (`--smoke-test --fake-audio --data-dir …` → 0). The panel was opened by hand on a Wayland
session and screenshotted: the scrim dims the shell, the panel is centred over the window, every row shows
the name, the vendor/version/origin, the state (and the reason in red for a broken plugin) and its buttons,
and the button that waits for a second click turns into "Really uninstall?" with the message ("… is used in
kick, Master. The effects stay in the project as pass-through slots …") beneath it.

With the **packaged** compressor the chain is Available → Install → Enable → it appears in the rack's
"+ Compressor" list; Disable → it disappears there and existing slots show "missing"; Uninstall of a used
plugin asks first. That part needs a packaged bundle (`cargo xtask package-plugins`) and was **not** run
here: the development build has no bundle in `<exe_dir>/plugins`.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop crates/application crates/adapters/mcp docs/superpowers/plans/2026-10-18-app-shell/task-32-plugin-manager.md
git commit -m "feat(desktop): plugin manager with install, enable and safe uninstall"
```
