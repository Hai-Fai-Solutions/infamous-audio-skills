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
