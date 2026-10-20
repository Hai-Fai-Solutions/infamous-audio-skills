//! Which of the shell's controls can be used right now.
//!
//! ONE rule for the whole shell: **a control is enabled when the model says the
//! action behind it is possible.** The model is the only source of truth; a view never
//! decides for itself whether a button may be pressed.
//!
//! The rule lives here, above `ui/`, so it is tested without a window. The views only
//! carry the answer to Vizia — and they must not turn it around: Vizia's `disabled`
//! means the opposite of "enabled".

use infamous_application::Command;

use crate::model::AppModel;
use crate::shortcuts::UiAction;

/// A control of the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Control {
    /// The New button of the toolbar.
    New,
    /// The Open button of the toolbar.
    Open,
    /// The Save button of the toolbar.
    Save,
    /// The Import button of the toolbar.
    Import,
    /// The Export button of the toolbar.
    Export,
    /// The Undo button of the toolbar.
    Undo,
    /// The Redo button of the toolbar.
    Redo,
    /// The Plugins button of the toolbar.
    Plugins,
    /// The Settings button of the toolbar.
    Settings,
    /// The transport's controls: play, seek and the loop.
    Transport,
}

impl Control {
    /// Every control of the shell.
    pub const ALL: [Control; 10] = [
        Control::New,
        Control::Open,
        Control::Save,
        Control::Import,
        Control::Export,
        Control::Undo,
        Control::Redo,
        Control::Plugins,
        Control::Settings,
        Control::Transport,
    ];

    /// The control's place in [`Control::ALL`].
    ///
    /// The order is the order of [`Control::ALL`]; a test pins the two together.
    pub fn index(self) -> usize {
        match self {
            Control::New => 0,
            Control::Open => 1,
            Control::Save => 2,
            Control::Import => 3,
            Control::Export => 4,
            Control::Undo => 5,
            Control::Redo => 6,
            Control::Plugins => 7,
            Control::Settings => 8,
            Control::Transport => 9,
        }
    }
}

/// Whether the model says the control can be used right now.
///
/// The rule, per control:
///
/// - **New** and **Open** are always there: the unsaved changes are asked about first
///   (the guard in front of them), so the user is never shut out of them.
/// - **Save** needs something to save: the project has unsaved changes.
/// - **Import** and **Export** need a project to import into and to export from.
/// - **Undo** and **Redo** follow the history.
/// - **Plugins** and **Settings** do not touch the open project, so they are always
///   there.
/// - **Transport** needs a project to play, to seek in and to loop.
pub fn is_enabled(control: Control, model: &AppModel) -> bool {
    let project = model.project.as_ref();
    match control {
        Control::New | Control::Open => true,
        Control::Save => project.is_some_and(|project| project.dirty),
        Control::Import | Control::Export | Control::Transport => project.is_some(),
        Control::Undo => model.history.can_undo,
        Control::Redo => model.history.can_redo,
        Control::Plugins | Control::Settings => true,
    }
}

/// Which of the shell's controls can be used, as the model sees it.
///
/// Every control is **enabled** when the model says the action behind it is possible.
/// The views read this answer and dim a control when it is *not* enabled; they never
/// decide for themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Controls {
    new: bool,
    open: bool,
    save: bool,
    import: bool,
    export: bool,
    undo: bool,
    redo: bool,
    plugins: bool,
    settings: bool,
    transport: bool,
}

impl Controls {
    /// The controls the model says can be used.
    pub fn of(model: &AppModel) -> Self {
        Self {
            new: is_enabled(Control::New, model),
            open: is_enabled(Control::Open, model),
            save: is_enabled(Control::Save, model),
            import: is_enabled(Control::Import, model),
            export: is_enabled(Control::Export, model),
            undo: is_enabled(Control::Undo, model),
            redo: is_enabled(Control::Redo, model),
            plugins: is_enabled(Control::Plugins, model),
            settings: is_enabled(Control::Settings, model),
            transport: is_enabled(Control::Transport, model),
        }
    }

    /// Whether the control can be used.
    pub fn get(&self, control: Control) -> bool {
        match control {
            Control::New => self.new,
            Control::Open => self.open,
            Control::Save => self.save,
            Control::Import => self.import,
            Control::Export => self.export,
            Control::Undo => self.undo,
            Control::Redo => self.redo,
            Control::Plugins => self.plugins,
            Control::Settings => self.settings,
            Control::Transport => self.transport,
        }
    }
}

/// One button of the toolbar.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolbarButton {
    /// The label on the button.
    pub label: &'static str,
    /// What the button does.
    pub action: UiAction,
    /// The control that says whether the button can be used.
    pub control: Control,
}

/// The toolbar's buttons: the label, the action and the control behind it.
///
/// The table is data, not code, so the view cannot forget a button and the rule
/// cannot be applied to one button and forgotten on the next.
pub fn toolbar_buttons() -> Vec<ToolbarButton> {
    vec![
        ToolbarButton {
            label: "New",
            action: UiAction::NewProject,
            control: Control::New,
        },
        ToolbarButton {
            label: "Open",
            action: UiAction::OpenProject,
            control: Control::Open,
        },
        ToolbarButton {
            label: "Save",
            action: UiAction::Run(Command::SaveProject),
            control: Control::Save,
        },
        ToolbarButton {
            label: "Import",
            action: UiAction::ImportStems,
            control: Control::Import,
        },
        ToolbarButton {
            label: "Export",
            action: UiAction::ExportMix,
            control: Control::Export,
        },
        ToolbarButton {
            label: "Undo",
            action: UiAction::Run(Command::Undo),
            control: Control::Undo,
        },
        ToolbarButton {
            label: "Redo",
            action: UiAction::Run(Command::Redo),
            control: Control::Redo,
        },
        ToolbarButton {
            label: "Plugins",
            action: UiAction::OpenPlugins,
            control: Control::Plugins,
        },
        ToolbarButton {
            label: "Settings",
            action: UiAction::OpenSettings,
            control: Control::Settings,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::Event;
    use infamous_domain::{Project, ProjectName};
    use infamous_units::SampleRate;
    use std::path::PathBuf;

    /// A model with nothing open.
    fn empty() -> AppModel {
        AppModel::new(Default::default())
    }

    /// A model with a clean project open.
    fn with_project() -> AppModel {
        let mut model = empty();
        let project = Project::new(ProjectName::new("Song").unwrap(), SampleRate(48_000));
        model.apply(&Event::ProjectOpened {
            project: Box::new(project),
            path: PathBuf::from("/m/Song.infamous"),
            read_only: false,
        });
        model
    }

    /// A model with a project that has unsaved changes.
    fn dirty() -> AppModel {
        let mut model = with_project();
        model.apply(&Event::DirtyChanged(true));
        model
    }

    #[test]
    fn save_is_enabled_exactly_when_the_project_is_dirty() {
        assert!(!is_enabled(Control::Save, &empty()));
        assert!(!is_enabled(Control::Save, &with_project()));
        assert!(is_enabled(Control::Save, &dirty()));
    }

    #[test]
    fn undo_and_redo_follow_the_history() {
        let mut model = with_project();
        assert!(!is_enabled(Control::Undo, &model));
        assert!(!is_enabled(Control::Redo, &model));
        model.apply(&Event::HistoryChanged {
            can_undo: true,
            can_redo: false,
        });
        assert!(is_enabled(Control::Undo, &model));
        assert!(!is_enabled(Control::Redo, &model));
        model.apply(&Event::HistoryChanged {
            can_undo: true,
            can_redo: true,
        });
        assert!(is_enabled(Control::Undo, &model));
        assert!(is_enabled(Control::Redo, &model));
    }

    #[test]
    fn the_project_actions_need_a_project() {
        for control in [Control::Import, Control::Export, Control::Transport] {
            assert!(!is_enabled(control, &empty()), "{control:?}");
            assert!(is_enabled(control, &with_project()), "{control:?}");
            assert!(is_enabled(control, &dirty()), "{control:?}");
        }
    }

    /// New and Open are always there: the unsaved changes are asked about before
    /// anything is replaced, so the button may always be pressed.
    #[test]
    fn a_project_can_be_created_or_opened_even_with_unsaved_changes() {
        for control in [Control::New, Control::Open] {
            assert!(is_enabled(control, &empty()), "{control:?}");
            assert!(is_enabled(control, &with_project()), "{control:?}");
            assert!(is_enabled(control, &dirty()), "{control:?}");
        }
    }

    #[test]
    fn the_plugin_list_and_the_settings_are_always_there() {
        for model in [empty(), with_project(), dirty()] {
            assert!(is_enabled(Control::Plugins, &model));
            assert!(is_enabled(Control::Settings, &model));
        }
    }

    #[test]
    fn the_snapshot_agrees_with_the_rule() {
        for model in [empty(), with_project(), dirty()] {
            let controls = Controls::of(&model);
            for control in Control::ALL {
                assert_eq!(
                    controls.get(control),
                    is_enabled(control, &model),
                    "{control:?}"
                );
            }
        }
    }

    #[test]
    fn the_toolbar_has_a_button_for_every_action_it_offers() {
        let buttons = toolbar_buttons();
        let labels: Vec<&str> = buttons.iter().map(|button| button.label).collect();
        assert_eq!(
            labels,
            [
                "New", "Open", "Save", "Import", "Export", "Undo", "Redo", "Plugins", "Settings"
            ]
        );
        // Every button has its own control, so no two buttons can be dimmed together
        // by accident.
        let mut controls: Vec<Control> = buttons.iter().map(|button| button.control).collect();
        controls.sort_by_key(|control| control.index());
        controls.dedup();
        assert_eq!(controls.len(), buttons.len());
    }

    #[test]
    fn a_toolbar_button_is_enabled_exactly_when_its_control_is() {
        for model in [empty(), with_project(), dirty()] {
            let controls = Controls::of(&model);
            for button in toolbar_buttons() {
                assert_eq!(
                    controls.get(button.control),
                    is_enabled(button.control, &model),
                    "{}",
                    button.label
                );
            }
        }
    }

    /// The order of [`Control::ALL`] and the order of [`Control::index`] are the same:
    /// a control that changed its place would sort the wrong way.
    #[test]
    fn the_controls_are_numbered_in_the_order_they_are_listed() {
        for (index, control) in Control::ALL.iter().enumerate() {
            assert_eq!(control.index(), index, "{control:?}");
        }
    }
}
