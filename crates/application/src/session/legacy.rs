//! One-way import of an old Python project (spec S16).
//!
//! The scanner only looks at the old project. The session then does what a user would do
//! by hand: it creates a new project and imports the audio files through the normal import
//! jobs, so the copying happens in the background, with progress and cancel. The old
//! project is never written to.

use std::path::{Path, PathBuf};

use infamous_domain::{RegionColour, RegionSpan};
use infamous_units::{FrameCount, SampleRate};

use super::SessionHandler;
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::legacy_ports::{LegacyRegion, SkippedItem};

impl<E: AudioEngine> SessionHandler<E> {
    /// The command that imports an old project.
    pub(super) fn import_legacy(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        let Command::ImportLegacyProject {
            source,
            parent,
            sample_rate,
        } = command
        else {
            return Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not a legacy command: {}", command.kind()),
            });
        };
        self.legacy_import(source, parent, *sample_rate)
    }

    /// Creates the new project from the plan and imports the audio through the normal
    /// import jobs.
    ///
    /// The old project is only read: the scanner's plan names the files, and the import
    /// jobs copy them into the new project folder.
    fn legacy_import(
        &mut self,
        source: &Path,
        parent: &Path,
        rate: SampleRate,
    ) -> Result<Vec<Event>, AppError> {
        // The unsaved changes are refused before the old project is even looked at.
        if self.is_dirty() {
            return Err(AppError::UnsavedChanges);
        }
        let scanner = self.legacy.as_ref().ok_or_else(|| AppError::Port {
            port: "LegacyScanner",
            message: "no legacy importer is configured".into(),
        })?;
        let plan = scanner.scan(source).map_err(|error| AppError::Port {
            port: "LegacyScanner",
            message: error.0,
        })?;
        // The new project is created the way a user would create it: the name comes from
        // the old project, and it is a valid name (the scanner refused the folder
        // otherwise).
        let mut events = self.create_and_install(&plan.name, parent, rate)?;
        // The old regions go straight into the new project, before any audio is ready:
        // there is no length to keep them inside yet (spec section 8).
        let mut skipped = Vec::new();
        self.place_legacy_regions(&plan.regions, rate, &mut skipped);
        // The UI is rebuilt from the event stream: the placed regions must be in it, even
        // when no import job will ever land to carry the announcement (an old project whose
        // audio was all skipped but whose `regions.json` survived).
        events.extend(self.project_changed());
        if !plan.audio_files.is_empty() {
            // The audio is carried over by the ordinary import jobs: the copying happens
            // in the background, with progress and cancel.
            let files: Vec<PathBuf> = plan.audio_files.clone();
            events.extend(self.handle_import(&Command::ImportStems(files))?);
        }
        let mut report = plan.report;
        report.skipped.extend(skipped);
        events.push(Event::LegacyReport {
            source: source.to_path_buf(),
            report,
        });
        Ok(events)
    }

    /// Puts the old regions into the new project; what cannot be placed is reported.
    ///
    /// A region that cannot be placed becomes a [`SkippedItem`] naming it — the rest of the
    /// regions still arrive. A name the rule refuses keeps the default `Region <id>` the new
    /// region was created with, and so does a colour outside the eight-entry palette.
    ///
    /// The regions wait for their stems: every old file name is remembered against the new
    /// region's id, and when that file's import job lands the stem's id is filled in (see
    /// `add_imported`).
    fn place_legacy_regions(
        &mut self,
        regions: &[LegacyRegion],
        rate: SampleRate,
        skipped: &mut Vec<SkippedItem>,
    ) {
        let Some(mut next) = self.project.clone() else {
            return;
        };
        for old in regions {
            let item = format!("region {}", old.name.trim());
            // Seconds → frames, refused when not finite or negative: old data is untrusted,
            // so a time that is not a real number is a report line, not a panic.
            let frames = |s: f64| {
                let f = s * f64::from(rate.0);
                (f.is_finite() && f >= 0.0).then(|| FrameCount(f.round() as u64))
            };
            let (Some(start), Some(end)) = (frames(old.start_seconds), frames(old.end_seconds))
            else {
                skipped.push(SkippedItem {
                    item,
                    reason: "its time is not a finite number".into(),
                });
                continue;
            };
            let placed = RegionSpan::new(start, end)
                .map_err(|e| e.to_string())
                .and_then(|span| next.add_region(span).map_err(|e| e.to_string()));
            let id = match placed {
                Ok(id) => id,
                Err(reason) => {
                    skipped.push(SkippedItem { item, reason });
                    continue;
                }
            };
            // A bad name or colour keeps the default the region was given.
            let _ = next.rename_region(id, &old.name);
            if let Ok(colour) = RegionColour::new(old.colour) {
                let _ = next.set_region_colour(id, colour);
            }
            let _ = next.set_region_looping(id, old.looping);
            for file in &old.stem_files {
                self.legacy_region_stems
                    .entry(file.clone())
                    .or_default()
                    .push(id);
            }
        }
        // Region data never reaches the engine; this is part of creating the project, not
        // a step in its history.
        self.project = Some(next);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;

    use infamous_domain::ProjectName;
    use infamous_units::{FrameCount, SampleRate};

    use crate::command::{Command, CommandId};
    use crate::event::Event;
    use crate::fakes::{
        FakeEngine, FakeJobRunner, FakeLegacyScanner, FakeProjectRepository, FakeStemImporter,
    };
    use crate::legacy_ports::{ImportReport, LegacyPlan, LegacyRegion};
    use crate::pipeline::CommandHandler;
    use crate::session::SessionHandler;

    fn region(name: &str, start: f64, end: f64, stems: &[&str]) -> LegacyRegion {
        LegacyRegion {
            name: name.into(),
            colour: 2,
            start_seconds: start,
            end_seconds: end,
            looping: true,
            stem_files: stems.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn import(
        regions: Vec<LegacyRegion>,
    ) -> (SessionHandler<FakeEngine>, FakeJobRunner, Vec<Event>) {
        import_audio(&["/old/stems/drums.wav", "/old/stems/bass.wav"], regions)
    }

    /// The same import with an explicit list of carried audio files.
    fn import_audio(
        audio_files: &[&str],
        regions: Vec<LegacyRegion>,
    ) -> (SessionHandler<FakeEngine>, FakeJobRunner, Vec<Event>) {
        let runner = FakeJobRunner::new();
        let plan = LegacyPlan {
            name: ProjectName::new("Old Song").unwrap(),
            audio_files: audio_files.iter().map(PathBuf::from).collect(),
            report: ImportReport::default(),
            regions,
        };
        let mut h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(FakeProjectRepository::new()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_legacy(Box::new(FakeLegacyScanner::new(plan)));
        let events = h
            .handle(
                CommandId(1),
                &Command::ImportLegacyProject {
                    source: PathBuf::from("/old"),
                    parent: PathBuf::from("/music"),
                    sample_rate: SampleRate(48_000),
                },
            )
            .unwrap();
        (h, runner, events)
    }

    fn land_all(h: &mut SessionHandler<FakeEngine>, runner: &FakeJobRunner) {
        while let Some(event) = runner.run_next() {
            h.handle(CommandId(2), &Command::JobUpdate(event)).unwrap();
        }
    }

    #[test]
    fn old_regions_arrive_in_frames_with_their_name_colour_and_loop_flag() {
        let (h, _, _) = import(vec![region("Verse", 1.0, 2.5, &[])]);
        let r = &h.project().unwrap().regions()[0];
        assert_eq!(r.name.as_str(), "Verse");
        assert_eq!(r.colour.index(), 2);
        assert!(r.looping);
        assert_eq!(
            (r.span.start(), r.span.end()),
            (FrameCount(48_000), FrameCount(120_000))
        );
    }

    #[test]
    fn a_region_gets_its_stems_as_their_imports_land() {
        let (mut h, runner, _) = import(vec![region("Groove", 0.0, 1.0, &["drums.wav"])]);
        assert!(
            h.project().unwrap().regions()[0].stems.is_empty(),
            "no stem has an id yet"
        );
        land_all(&mut h, &runner);
        let project = h.project().unwrap();
        let drums = project
            .stems()
            .iter()
            .find(|s| s.name == "drums")
            .unwrap()
            .id;
        assert_eq!(project.regions()[0].stems, BTreeSet::from([drums]));
    }

    #[test]
    fn a_region_that_cannot_be_placed_is_reported_and_the_rest_imports() {
        let (h, _, events) = import(vec![
            region("Broken", 3.0, 2.0, &[]),
            region("Nan", f64::NAN, 2.0, &[]),
            region("Fine", 0.0, 1.0, &[]),
        ]);
        assert_eq!(h.project().unwrap().regions().len(), 1);
        let report = events
            .iter()
            .find_map(|e| match e {
                Event::LegacyReport { report, .. } => Some(report.clone()),
                _ => None,
            })
            .unwrap();
        let items: Vec<&str> = report.skipped.iter().map(|s| s.item.as_str()).collect();
        assert!(items.contains(&"region Broken") && items.contains(&"region Nan"));
    }

    #[test]
    fn a_bad_name_or_colour_falls_back_to_the_defaults() {
        let mut bad = region("   ", 0.0, 1.0, &[]);
        bad.colour = 99;
        let (h, _, _) = import(vec![bad]);
        let r = &h.project().unwrap().regions()[0];
        assert_eq!(r.name.as_str(), "Region 1");
        assert_eq!(r.colour.index(), 1);
    }

    #[test]
    fn placing_the_regions_is_not_an_undo_step() {
        let (mut h, _, _) = import(vec![region("Verse", 0.0, 1.0, &[])]);
        let _ = h.handle(CommandId(3), &Command::Undo);
        assert_eq!(h.project().unwrap().regions().len(), 1);
    }

    /// The first `ProjectChanged` of the stream carries the placed regions: the desktop
    /// model is a pure function of the events, rebuilt from `ProjectOpened`/`ProjectChanged`.
    #[test]
    fn the_placed_regions_are_announced_before_the_audio_lands() {
        let (_, _, events) = import(vec![region("Verse", 0.0, 1.0, &["drums.wav"])]);
        let announced = events
            .iter()
            .find_map(|e| match e {
                Event::ProjectChanged(p) => Some(p.as_ref().clone()),
                _ => None,
            })
            .expect("the placed regions must reach the event stream");
        assert_eq!(announced.regions().len(), 1);
        assert_eq!(announced.regions()[0].name.as_str(), "Verse");
        assert!(
            announced.regions()[0].stems.is_empty(),
            "the fill-in waits for the import jobs"
        );
    }

    /// An old project whose audio was all skipped but whose `regions.json` survived: no
    /// import job will ever land to carry a `ProjectChanged`, so the announcement at
    /// placement time is the only one the UI ever sees.
    #[test]
    fn the_placed_regions_are_announced_even_when_no_audio_is_carried() {
        let (_, _, events) = import_audio(&[], vec![region("Verse", 0.0, 1.0, &[])]);
        let announced = events
            .iter()
            .find_map(|e| match e {
                Event::ProjectChanged(p) => Some(p.as_ref().clone()),
                _ => None,
            })
            .expect("with no audio files the placement is the only announcement");
        assert_eq!(announced.regions().len(), 1);
        assert_eq!(announced.regions()[0].name.as_str(), "Verse");
    }

    /// The property `placing_the_regions_is_not_an_undo_step` cannot show: history is
    /// cleared at `create_and_install`, so no later Undo bottoms out above the placed
    /// regions — an edit, its undo and its redo leave them and their stem sets intact.
    #[test]
    fn placed_regions_survive_a_later_edit_undo_and_redo() {
        let (mut h, runner, _) = import(vec![region("Verse", 0.0, 1.0, &["drums.wav"])]);
        land_all(&mut h, &runner);
        assert!(!h.project().unwrap().regions()[0].stems.is_empty());
        h.handle(CommandId(3), &Command::Undo).unwrap();
        h.handle(CommandId(4), &Command::Redo).unwrap();
        let project = h.project().unwrap();
        assert_eq!(project.regions().len(), 1, "the region survived");
        assert_eq!(project.regions()[0].name.as_str(), "Verse");
        let drums = project
            .stems()
            .iter()
            .find(|s| s.name == "drums")
            .unwrap()
            .id;
        assert_eq!(project.regions()[0].stems, BTreeSet::from([drums]));
    }

    #[test]
    fn an_unknown_stem_file_is_ignored() {
        let (mut h, runner, _) = import(vec![region("Solo", 0.0, 1.0, &["kazoo.wav"])]);
        land_all(&mut h, &runner);
        assert!(h.project().unwrap().regions()[0].stems.is_empty());
    }
}
