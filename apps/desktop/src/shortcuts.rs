//! Keyboard shortcuts as pure data: which chord means which action.
//!
//! The table is plain data and the decision is a pure function of the chord and the
//! model, so the shortcuts are tested headless: no window, no Vizia, no event loop.

use infamous_application::Command;

use crate::model::AppModel;

/// The keys the app binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyName {
    /// The space bar.
    Space,
    /// Z.
    Z,
    /// Y.
    Y,
    /// S.
    S,
    /// O.
    O,
    /// I.
    I,
    /// N.
    N,
    /// E.
    E,
    /// The comma.
    Comma,
    /// The Delete key: with a region selected, it removes that region (spec section 6).
    Delete,
}

/// A key with its modifiers. `ctrl_or_cmd` is Ctrl on Linux and Cmd on macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    /// The key.
    pub code: KeyName,
    /// Whether the platform's "command" modifier is held.
    pub ctrl_or_cmd: bool,
    /// Whether shift is held.
    pub shift: bool,
}

/// What the UI should do. Commands go to the pump; the rest open dialogs or screens.
#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    /// Send the command to the application.
    Run(Command),
    /// Play what is stopped, pause what is playing.
    ///
    /// The transport's play button sends this: the button does not know the state, so
    /// the window decides, exactly as the space bar does.
    TogglePlay,
    /// Create a project.
    NewProject,
    /// Open a project folder.
    OpenProject,
    /// Import audio files into the open project.
    ImportStems,
    /// Render the mix to a file.
    ExportMix,
    /// Show the plugin list.
    OpenPlugins,
    /// Show the settings.
    OpenSettings,
    /// Import an old project.
    OpenLegacyImport,
}

impl UiAction {
    /// Whether the action opens a modal dialog of the platform.
    ///
    /// A dialog takes the keyboard with it: the button that opened it must not stay
    /// focused, or the next Space press would open the dialog again and the import
    /// would run a second time.
    pub fn opens_a_dialog(&self) -> bool {
        matches!(self, UiAction::ImportStems | UiAction::ExportMix)
    }
}

/// The action for `chord`, if any.
///
/// The space bar is the only chord that depends on the model: it plays what is stopped
/// and pauses what is playing. Everything else is a fixed table.
///
/// `editing_text` says whether a text field of the window is being edited. While it
/// is, the keyboard belongs to the field: the app-level shortcuts do not act, so that
/// typing a name with a space does not start the transport.
pub fn action_for(chord: Chord, model: &AppModel, editing_text: bool) -> Option<UiAction> {
    if editing_text {
        return None;
    }
    match (chord.code, chord.ctrl_or_cmd, chord.shift) {
        (KeyName::Space, false, false) => Some(UiAction::Run(toggle_play(model))),
        (KeyName::Z, true, false) => Some(UiAction::Run(Command::Undo)),
        (KeyName::Z, true, true) | (KeyName::Y, true, false) => Some(UiAction::Run(Command::Redo)),
        (KeyName::S, true, false) => Some(UiAction::Run(Command::SaveProject)),
        (KeyName::O, true, false) => Some(UiAction::OpenProject),
        (KeyName::I, true, false) => Some(UiAction::ImportStems),
        (KeyName::N, true, false) => Some(UiAction::NewProject),
        (KeyName::E, true, false) => Some(UiAction::ExportMix),
        (KeyName::Comma, true, false) => Some(UiAction::OpenSettings),
        (KeyName::Delete, false, false) => model
            .selected_region
            .map(|region| UiAction::Run(Command::RemoveRegion(region))),
        _ => None,
    }
}

/// The command the play/pause control sends: play what is stopped, pause what is playing.
///
/// The transport's button and the space bar do the same thing, so they share this.
pub fn toggle_play(model: &AppModel) -> Command {
    if model.transport.playing {
        Command::Pause
    } else {
        Command::Play
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::Event;

    fn ctrl(code: KeyName) -> Chord {
        Chord {
            code,
            ctrl_or_cmd: true,
            shift: false,
        }
    }
    fn plain(code: KeyName) -> Chord {
        Chord {
            code,
            ctrl_or_cmd: false,
            shift: false,
        }
    }

    #[test]
    fn space_toggles_play_and_pause_from_the_transport_state() {
        let mut m = AppModel::new(Default::default());
        assert_eq!(
            action_for(plain(KeyName::Space), &m, false),
            Some(UiAction::Run(Command::Play))
        );
        m.apply(&Event::Played);
        assert_eq!(
            action_for(plain(KeyName::Space), &m, false),
            Some(UiAction::Run(Command::Pause))
        );
    }

    #[test]
    fn the_play_button_plays_what_is_stopped_and_pauses_what_is_playing() {
        let mut m = AppModel::new(Default::default());
        assert_eq!(toggle_play(&m), Command::Play);
        m.apply(&Event::Played);
        assert_eq!(toggle_play(&m), Command::Pause);
        m.apply(&Event::Paused);
        assert_eq!(toggle_play(&m), Command::Play);
    }

    #[test]
    fn undo_redo_and_save_use_the_platform_modifier() {
        let m = AppModel::new(Default::default());
        assert_eq!(
            action_for(ctrl(KeyName::Z), &m, false),
            Some(UiAction::Run(Command::Undo))
        );
        assert_eq!(
            action_for(
                Chord {
                    shift: true,
                    ..ctrl(KeyName::Z)
                },
                &m,
                false
            ),
            Some(UiAction::Run(Command::Redo))
        );
        assert_eq!(
            action_for(ctrl(KeyName::Y), &m, false),
            Some(UiAction::Run(Command::Redo))
        );
        assert_eq!(
            action_for(ctrl(KeyName::S), &m, false),
            Some(UiAction::Run(Command::SaveProject))
        );
        assert_eq!(
            action_for(ctrl(KeyName::O), &m, false),
            Some(UiAction::OpenProject)
        );
        assert_eq!(
            action_for(ctrl(KeyName::I), &m, false),
            Some(UiAction::ImportStems)
        );
        assert_eq!(
            action_for(ctrl(KeyName::N), &m, false),
            Some(UiAction::NewProject)
        );
    }

    /// The settings screen has a shortcut of its own, so that it can be opened
    /// without the mouse.
    #[test]
    fn the_settings_screen_has_a_shortcut() {
        let m = AppModel::new(Default::default());
        assert_eq!(
            action_for(ctrl(KeyName::Comma), &m, false),
            Some(UiAction::OpenSettings)
        );
        assert_eq!(action_for(plain(KeyName::Comma), &m, false), None);
    }

    #[test]
    fn letters_without_the_modifier_and_unknown_chords_do_nothing() {
        let m = AppModel::new(Default::default());
        assert_eq!(action_for(plain(KeyName::Z), &m, false), None);
        assert_eq!(
            action_for(
                Chord {
                    shift: true,
                    ..plain(KeyName::Space)
                },
                &m,
                false
            ),
            None
        );
        assert_eq!(action_for(ctrl(KeyName::Space), &m, false), None);
    }

    /// **While a text field is being edited, the keyboard belongs to the field.**
    ///
    /// The space bar plays the transport, and the space bar is also a character the
    /// user types: without this rule, typing a name with a space starts the playback.
    #[test]
    fn the_shortcuts_do_not_act_while_a_text_field_is_being_edited() {
        let m = AppModel::new(Default::default());
        for chord in [
            plain(KeyName::Space),
            ctrl(KeyName::Z),
            ctrl(KeyName::S),
            ctrl(KeyName::N),
            ctrl(KeyName::Comma),
        ] {
            assert_eq!(
                action_for(chord, &m, true),
                None,
                "the keyboard belongs to the text field: {chord:?}"
            );
        }
    }

    /// **Delete with a region selected removes that region (spec section 6); without a
    /// selection it does nothing** — a Delete that removes *something anyway* would
    /// delete work the user never pointed at.
    #[test]
    fn delete_with_a_region_selected_removes_it_and_without_one_does_nothing() {
        let mut m = AppModel::new(Default::default());
        assert_eq!(action_for(plain(KeyName::Delete), &m, false), None);
        m.apply(&Event::RegionAdded(infamous_domain::RegionId(4)));
        assert_eq!(
            action_for(plain(KeyName::Delete), &m, false),
            Some(UiAction::Run(Command::RemoveRegion(
                infamous_domain::RegionId(4)
            )))
        );
        assert_eq!(
            action_for(ctrl(KeyName::Delete), &m, false),
            None,
            "Delete has no modifier chord"
        );
    }

    /// The actions that open a dialog of the platform are the two that ask the user
    /// for files.
    #[test]
    fn the_actions_that_open_a_dialog_are_the_two_that_ask_for_files() {
        assert!(UiAction::ImportStems.opens_a_dialog());
        assert!(UiAction::ExportMix.opens_a_dialog());
        for action in [
            UiAction::NewProject,
            UiAction::OpenProject,
            UiAction::OpenPlugins,
            UiAction::OpenSettings,
            UiAction::OpenLegacyImport,
            UiAction::TogglePlay,
        ] {
            assert!(!action.opens_a_dialog(), "{action:?}");
        }
    }

    /// The chords the window binds and nothing else.
    #[test]
    fn the_table_binds_exactly_the_documented_chords() {
        let mut m = AppModel::new(Default::default());
        // Delete acts on the selected region, so the model has one for the table walk.
        m.selected_region = Some(infamous_domain::RegionId(1));
        let bound = [
            (KeyName::Space, false, false),
            (KeyName::Z, true, false),
            (KeyName::Z, true, true),
            (KeyName::Y, true, false),
            (KeyName::S, true, false),
            (KeyName::O, true, false),
            (KeyName::I, true, false),
            (KeyName::N, true, false),
            (KeyName::E, true, false),
            (KeyName::Comma, true, false),
            (KeyName::Delete, false, false),
        ];
        for code in [
            KeyName::Space,
            KeyName::Z,
            KeyName::Y,
            KeyName::S,
            KeyName::O,
            KeyName::I,
            KeyName::N,
            KeyName::E,
            KeyName::Comma,
            KeyName::Delete,
        ] {
            for ctrl_or_cmd in [false, true] {
                for shift in [false, true] {
                    let chord = Chord {
                        code,
                        ctrl_or_cmd,
                        shift,
                    };
                    assert_eq!(
                        action_for(chord, &m, false).is_some(),
                        bound.contains(&(code, ctrl_or_cmd, shift)),
                        "{code:?} ctrl={ctrl_or_cmd} shift={shift}"
                    );
                }
            }
        }
    }
}
