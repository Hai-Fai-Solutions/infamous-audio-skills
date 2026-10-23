//! What the region strip and the region export dialog decide, headless.
//!
//! The strip's buttons and the dialog's fields are views without rules of their own:
//! every message they send becomes a [`Command`] here. The rules live in this module
//! and are tested without a window: the empty stem set means *every* stem (W10), a
//! palette index outside the palette is no colour at all, and the repetitions of the
//! export stay in 1…[`MAX_REPETITIONS`].

use std::collections::BTreeSet;

use infamous_application::{Command, MAX_REPETITIONS, RegionExportKind, RegionExportRequest};
use infamous_domain::{ExportFormat, ExportSettings, LoopRegion, RegionColour, RegionId, StemId};

use crate::model::RegionView;

/// What the region strip asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum StripMsg {
    /// A new name was committed.
    Rename(String),
    /// A palette colour was picked.
    Colour(u8),
    /// The export-default loop flag.
    Looping(bool),
    /// Loop playback over the region.
    LoopPlayback,
    /// A stem's toggle was clicked.
    ToggleStem(StemId),
    /// Remove the region.
    Delete,
    /// Open the export dialog (the window opens it; this is no command).
    OpenExport,
}

/// Whether `stem` shows ticked; an empty set ticks every stem (W10: an empty set
/// means every prepared stem, so the region always exports something).
pub fn stem_ticked(region: &RegionView, stem: StemId) -> bool {
    region.stems.is_empty() || region.stems.contains(&stem)
}

/// The command a strip message sends, if any.
///
/// `stems` is every stem the strip offers a toggle for. `OpenExport` sends nothing:
/// the window opens the dialog itself (a dialog is not a command).
pub fn strip_command(msg: &StripMsg, region: &RegionView, stems: &[StemId]) -> Option<Command> {
    let id = region.id;
    match msg {
        StripMsg::Rename(name) => Some(Command::RenameRegion {
            region: id,
            name: name.clone(),
        }),
        StripMsg::Colour(index) => RegionColour::new(*index)
            .ok()
            .map(|colour| Command::SetRegionColour { region: id, colour }),
        StripMsg::Looping(looping) => Some(Command::SetRegionLooping {
            region: id,
            looping: *looping,
        }),
        StripMsg::LoopPlayback => LoopRegion::new(region.start, region.end)
            .ok()
            .map(|loop_region| Command::SetLoop(Some(loop_region))),
        StripMsg::Delete => Some(Command::RemoveRegion(id)),
        StripMsg::OpenExport => None,
        StripMsg::ToggleStem(stem) => {
            // The set the toggle works on: whatever the region shows ticked now —
            // an empty set (all) becomes the full list first.
            let mut ticked: BTreeSet<StemId> = stems
                .iter()
                .copied()
                .filter(|stem| stem_ticked(region, *stem))
                .collect();
            if ticked.contains(stem) {
                // A region always exports something: the last ticked stem stays.
                if ticked.len() == 1 {
                    return None;
                }
                ticked.remove(stem);
            } else {
                ticked.insert(*stem);
            }
            // Ticking the last unticked stem means "all" again (the empty set), not
            // an explicit list of every stem.
            let all: BTreeSet<StemId> = stems.iter().copied().collect();
            let set = if ticked == all {
                BTreeSet::new()
            } else {
                ticked
            };
            Some(Command::SetRegionStems {
                region: id,
                stems: set,
            })
        }
    }
}

/// What the export dialog holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionExportDraft {
    /// The region to export.
    pub region: RegionId,
    /// Mixdown or stems.
    pub kind: RegionExportKind,
    /// How many times the region is rendered.
    pub repetitions: u8,
    /// The file format the dialog offers; it starts on the export settings' one.
    pub format: ExportFormat,
}

impl RegionExportDraft {
    /// The dialog's start for `region`: a mixdown, 4 repetitions when the region
    /// loops (the export default), else 1, in the export settings' file format.
    pub fn for_region(region: &RegionView, settings: &ExportSettings) -> Self {
        Self {
            region: region.id,
            kind: RegionExportKind::Mixdown,
            repetitions: if region.looping { 4 } else { 1 },
            format: settings.format,
        }
    }

    /// The command that runs the export with the export settings.
    ///
    /// The repetitions are clamped into 1…[`MAX_REPETITIONS`] on the way out: the
    /// dialog clamps them too, but the command must not trust the dialog (the same
    /// rule the application enforces when it executes the request).
    pub fn request(&self, settings: &ExportSettings) -> Command {
        Command::ExportRegion(Box::new(RegionExportRequest {
            region: self.region,
            kind: self.kind,
            repetitions: self.repetitions.clamp(1, MAX_REPETITIONS),
            format: self.format,
            mode: settings.mode,
            target_lufs: settings.target_lufs,
            ceiling_db: settings.ceiling_db,
        }))
    }
}

/// What the dialog's repetition stepper shows after one press of `+` (`up`) or `−`,
/// always inside 1…[`MAX_REPETITIONS`].
pub fn step_repetitions(current: u8, up: bool) -> u8 {
    if up {
        current.saturating_add(1).min(MAX_REPETITIONS)
    } else {
        current.saturating_sub(1).max(1)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use infamous_application::{Command, RegionExportKind};
    use infamous_domain::{AppSettings, ExportFormat, LoopRegion, RegionId, StemId};
    use infamous_units::FrameCount;

    use super::*;
    use crate::model::RegionView;

    fn region(stems: &[u32], looping: bool) -> RegionView {
        RegionView {
            id: RegionId(2),
            name: "Verse".into(),
            colour: 1,
            start: FrameCount(100),
            end: FrameCount(200),
            looping,
            stems: stems.iter().map(|s| StemId(*s)).collect(),
        }
    }

    const ALL: [StemId; 3] = [StemId(1), StemId(2), StemId(3)];

    /// **An empty stem set shows every stem ticked** (W10): the region exports every
    /// prepared stem until the user unticks one.
    #[test]
    fn an_empty_set_shows_every_stem_ticked() {
        assert!(ALL.iter().all(|s| stem_ticked(&region(&[], false), *s)));
        assert!(!stem_ticked(&region(&[1], false), StemId(2)));
    }

    /// **Unticking a stem from "all" writes the explicit set "all but that one".**
    #[test]
    fn unticking_from_all_keeps_the_others() {
        assert_eq!(
            strip_command(&StripMsg::ToggleStem(StemId(2)), &region(&[], false), &ALL),
            Some(Command::SetRegionStems {
                region: RegionId(2),
                stems: BTreeSet::from([StemId(1), StemId(3)])
            })
        );
    }

    /// **Ticking the last unticked stem collapses back to the empty set** — which
    /// means "all" again, not "these exact stems".
    #[test]
    fn ticking_the_last_one_means_all_again() {
        assert_eq!(
            strip_command(
                &StripMsg::ToggleStem(StemId(3)),
                &region(&[1, 2], false),
                &ALL
            ),
            Some(Command::SetRegionStems {
                region: RegionId(2),
                stems: BTreeSet::new()
            })
        );
    }

    /// **The only ticked stem cannot be unticked**: a region always exports something.
    #[test]
    fn the_only_ticked_stem_cannot_be_unticked() {
        assert_eq!(
            strip_command(&StripMsg::ToggleStem(StemId(1)), &region(&[1], false), &ALL),
            None
        );
    }

    /// Every other strip message becomes its own command; a colour outside the palette
    /// and the "open the dialog" message become no command at all.
    #[test]
    fn the_other_strip_messages_become_their_commands() {
        let r = region(&[], false);
        assert_eq!(
            strip_command(&StripMsg::Rename("Chorus".into()), &r, &ALL),
            Some(Command::RenameRegion {
                region: RegionId(2),
                name: "Chorus".into()
            })
        );
        assert_eq!(
            strip_command(&StripMsg::Looping(true), &r, &ALL),
            Some(Command::SetRegionLooping {
                region: RegionId(2),
                looping: true
            })
        );
        assert_eq!(
            strip_command(&StripMsg::LoopPlayback, &r, &ALL),
            Some(Command::SetLoop(Some(
                LoopRegion::new(FrameCount(100), FrameCount(200)).unwrap()
            )))
        );
        assert_eq!(
            strip_command(&StripMsg::Delete, &r, &ALL),
            Some(Command::RemoveRegion(RegionId(2)))
        );
        assert_eq!(
            strip_command(&StripMsg::Colour(5), &r, &ALL),
            Some(Command::SetRegionColour {
                region: RegionId(2),
                colour: RegionColour::new(5).unwrap(),
            }),
            "a palette slot becomes SetRegionColour for that region and that slot"
        );
        assert_eq!(
            strip_command(&StripMsg::Colour(9), &r, &ALL),
            None,
            "not a palette colour"
        );
        assert_eq!(strip_command(&StripMsg::OpenExport, &r, &ALL), None);
    }

    /// The dialog opens on a mixdown, with four repetitions for a looping region (the
    /// export default) and one for anything else, on the settings' file format.
    #[test]
    fn a_looping_region_presets_four_repetitions() {
        let settings = AppSettings::default().export;
        assert_eq!(
            RegionExportDraft::for_region(&region(&[], true), &settings).repetitions,
            4
        );
        assert_eq!(
            RegionExportDraft::for_region(&region(&[], false), &settings).repetitions,
            1
        );
        assert_eq!(
            RegionExportDraft::for_region(&region(&[], false), &settings).format,
            settings.format,
            "the dialog starts on the export settings' format"
        );
    }

    /// The request carries the export settings, and the repetitions the dialog was
    /// asked for are clamped into 1…[`MAX_REPETITIONS`] on the way out.
    #[test]
    fn the_request_takes_the_export_settings_and_clamps_the_repetitions() {
        let settings = AppSettings::default().export;
        let mut draft = RegionExportDraft::for_region(&region(&[], false), &settings);
        draft.kind = RegionExportKind::Stems;
        draft.repetitions = 40;
        let Command::ExportRegion(request) = draft.request(&settings) else {
            panic!("not an export")
        };
        assert_eq!(request.repetitions, 16);
        assert_eq!(request.kind, RegionExportKind::Stems);
        assert_eq!(
            (request.format, request.mode),
            (settings.format, settings.mode)
        );
        assert_eq!(
            (request.target_lufs, request.ceiling_db),
            (settings.target_lufs, settings.ceiling_db),
            "the loudness target and the ceiling come from the settings too"
        );

        // A stray zero renders nothing: the clamp brings it back to one.
        draft.repetitions = 0;
        let Command::ExportRegion(request) = draft.request(&settings) else {
            panic!("not an export")
        };
        assert_eq!(request.repetitions, 1);

        // The format the dialog itself picked wins over the setting it started on.
        draft.format = ExportFormat::Pcm24;
        let Command::ExportRegion(request) = draft.request(&settings) else {
            panic!("not an export")
        };
        assert_eq!(request.format, ExportFormat::Pcm24);
    }

    /// **The repetitions stepper never leaves 1…16** — neither downwards (a `-` press
    /// on one) nor upwards (enough `+` presses on sixteen), and not through a stray
    /// value either.
    #[test]
    fn the_repetition_stepper_stays_between_one_and_sixteen() {
        assert_eq!(step_repetitions(1, false), 1);
        assert_eq!(step_repetitions(4, false), 3);
        assert_eq!(step_repetitions(15, true), 16);
        assert_eq!(step_repetitions(16, true), 16);
        assert_eq!(
            step_repetitions(0, false),
            1,
            "a stray zero comes back to 1"
        );
        assert_eq!(
            step_repetitions(u8::MAX, true),
            16,
            "an oversized value clamps instead of overflowing"
        );
    }
}
