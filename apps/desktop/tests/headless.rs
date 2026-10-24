//! The whole stack, headless: fake audio device, real files, real jobs.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use infamous_adapter_plugins::PluginDirs;
use infamous_adapter_storage::FolderRepository;
use infamous_application::{
    Command, EngineTelemetry, Event, ExportRequest, OpenMode, ProjectRepository, StorageError,
};
use infamous_desktop::bootstrap::{Options, Runtime, build};
use infamous_desktop::paths::Paths;
use infamous_domain::{ExportFormat, ExportMode, ProjectName, StemId};
use infamous_units::SampleRate;

/// Waits until the file is there.
///
/// The autosave is carried out by the writer thread, so the file is a moment behind the
/// command that armed the write.
fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(path.exists(), "{} was not written", path.display());
}

fn tone(path: &Path, rate: u32, frames: u32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        let v = ((2.0 * std::f32::consts::PI * 440.0 * n as f32 / rate as f32).sin()
            * 0.5
            * 32_767.0) as i16;
        w.write_sample(v).unwrap();
        w.write_sample(v).unwrap();
    }
    w.finalize().unwrap();
}

fn runtime(root: &Path) -> Runtime {
    build(Options {
        paths: Paths::under(root),
        fake_audio: true,
        allow_third_party_override: None,
        writer: None,
    })
    .unwrap()
}

/// Drains job results until `done` accepts the events seen so far (ten seconds at most).
fn until(rt: &mut Runtime, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
    let mut all = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        all.extend(rt.drain_jobs());
        if done(&all) {
            return all;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out; saw {all:?}");
}

#[test]
fn a_project_is_created_imported_played_saved_exported_and_reopened() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("in")).unwrap();
    let wav = root.path().join("in/kick.wav");
    tone(&wav, 44_100, 44_100);
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();

    // create and import
    let events = rt
        .execute(Command::NewProject {
            name: ProjectName::new("Song").unwrap(),
            parent: parent.clone(),
            sample_rate: SampleRate(48_000),
        })
        .unwrap();
    assert!(matches!(events[0], Event::ProjectOpened { .. }));
    rt.execute(Command::ImportStems(vec![wav])).unwrap();
    let events = until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::StemAdded { .. }))
    });
    assert!(events.iter().any(|e| matches!(e, Event::JobFinished(_))));

    // play: the fake device is driven by hand
    rt.execute(Command::Play).unwrap();
    let backend = rt.fake_backend.clone().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut heard = false;
    while Instant::now() < deadline && !heard {
        heard = backend.drive(256).iter().any(|v| *v != 0.0);
    }
    assert!(heard, "the imported stem is audible");
    // a few more blocks, so the fade-in has finished and the meters show the steady level
    for _ in 0..16 {
        backend.drive(256);
    }
    let snapshot = rt.telemetry.snapshot();
    assert!(snapshot.master.left > 0.1, "{:?}", snapshot.master);
    assert_eq!(snapshot.stems.len(), 1);
    rt.execute(Command::Pause).unwrap();

    // save, export
    rt.execute(Command::SaveProject).unwrap();
    let mix = root.path().join("mix.wav");
    rt.execute(Command::ExportMix(Box::new(ExportRequest {
        path: mix.clone(),
        format: ExportFormat::Float32,
        mode: ExportMode::Peak,
        target_lufs: -23.0,
        ceiling_db: -1.0,
    })))
    .unwrap();
    until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::ExportFinished { .. }))
    });
    let reader = hound::WavReader::open(&mix).unwrap();
    assert_eq!(reader.spec().channels, 2);
    assert!(
        (i64::from(reader.duration()) - 48_000).abs() < 100,
        "{} frames",
        reader.duration()
    );

    // close and reopen: the stem comes back through a prepare job
    rt.execute(Command::CloseProject {
        discard_changes: false,
    })
    .unwrap();
    let project_dir: PathBuf = parent.join("Song.infamous");
    rt.execute(Command::OpenProject {
        path: project_dir,
        read_only: false,
    })
    .unwrap();
    until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::StemReady { .. }))
    });
    rt.shutdown();
}

/// The whole waveform-editor feature through the real adapters: import a tone, peaks
/// arrive from the cache file, a region is created, renamed, dragged in one gesture,
/// looped, exported four times, and both the region and the waveform survive a reopen.
#[test]
fn a_region_is_marked_looped_exported_and_survives_a_reopen() {
    use infamous_application::{RegionExportKind, RegionExportRequest};
    use infamous_domain::RegionId;
    use infamous_units::FrameCount;

    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("in")).unwrap();
    let wav = root.path().join("in/kick.wav");
    tone(&wav, 48_000, 48_000 * 2);
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject {
        name: ProjectName::new("Song").unwrap(),
        parent: parent.clone(),
        sample_rate: SampleRate(48_000),
    })
    .unwrap();
    rt.execute(Command::ImportStems(vec![wav])).unwrap();

    // The waveform arrives after the stem, from a peak file in cache/.
    let events = until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::PeaksReady { .. }))
    });
    let key = events
        .iter()
        .find_map(|e| match e {
            Event::PeaksReady { key, peaks } => {
                assert_eq!(peaks.frames(), 96_000);
                Some(key.clone())
            }
            _ => None,
        })
        .unwrap();
    let project_dir = parent.join("Song.infamous");
    assert!(project_dir.join(format!("cache/{}.peaks", key.0)).is_file());

    // A region, renamed, dragged in one gesture, looped.
    rt.execute(Command::AddRegion {
        start: FrameCount(12_000),
        end: FrameCount(24_000),
    })
    .unwrap();
    rt.execute(Command::RenameRegion {
        region: RegionId(1),
        name: "Hit".into(),
    })
    .unwrap();
    rt.execute(Command::BeginGesture).unwrap();
    for start in [13_000, 14_000, 15_000] {
        rt.execute(Command::MoveRegion {
            region: RegionId(1),
            start: FrameCount(start),
        })
        .unwrap();
    }
    rt.execute(Command::EndGesture).unwrap();
    rt.execute(Command::SetLoop(Some(
        infamous_domain::LoopRegion::new(FrameCount(15_000), FrameCount(27_000)).unwrap(),
    )))
    .unwrap();

    // Export it four times as a mixdown: one file, four region lengths long.
    rt.execute(Command::ExportRegion(Box::new(RegionExportRequest {
        region: RegionId(1),
        kind: RegionExportKind::Mixdown,
        repetitions: 4,
        format: ExportFormat::Float32,
        mode: ExportMode::Peak,
        target_lufs: -23.0,
        ceiling_db: -1.0,
    })))
    .unwrap();
    let events = until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::RegionExported { .. }))
    });
    let path = events
        .iter()
        .find_map(|e| match e {
            Event::RegionExported { paths, .. } => Some(paths[0].clone()),
            _ => None,
        })
        .unwrap();
    assert!(path.starts_with(project_dir.join("exports")));
    assert_eq!(hound::WavReader::open(&path).unwrap().duration(), 48_000);

    // Save, close, reopen: the region is there and the waveform comes from the file.
    rt.execute(Command::SaveProject).unwrap();
    rt.execute(Command::CloseProject {
        discard_changes: false,
    })
    .unwrap();
    let events = rt
        .execute(Command::OpenProject {
            path: project_dir.clone(),
            read_only: false,
        })
        .unwrap();
    let project = events
        .iter()
        .find_map(|e| match e {
            Event::ProjectOpened { project, .. } => Some(project.clone()),
            _ => None,
        })
        .unwrap();
    let region = &project.regions()[0];
    assert_eq!(
        (region.name.as_str(), region.span.start()),
        ("Hit", FrameCount(15_000))
    );
    until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::PeaksReady { .. }))
    });
    rt.shutdown();
}

/// A project whose `audio/` folder is a symlink out of the project folder: the import must
/// fail, and nothing may be written outside the project folder.
#[cfg(unix)]
#[test]
fn a_symlinked_audio_folder_makes_the_import_fail_and_writes_nothing_outside() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("in")).unwrap();
    let wav = root.path().join("in/kick.wav");
    tone(&wav, 44_100, 44_100);
    let outside = tempfile::tempdir().unwrap();
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject {
        name: ProjectName::new("Song").unwrap(),
        parent: parent.clone(),
        sample_rate: SampleRate(48_000),
    })
    .unwrap();

    // The audio folder of the project points out of the project folder.
    let project_dir = parent.join("Song.infamous");
    std::fs::remove_dir(project_dir.join("audio")).unwrap();
    std::os::unix::fs::symlink(outside.path(), project_dir.join("audio")).unwrap();

    rt.execute(Command::ImportStems(vec![wav])).unwrap();
    let events = until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::JobFailed { .. }))
    });
    let failure = events
        .iter()
        .find_map(|event| match event {
            Event::JobFailed { label, message, .. } => Some((label.clone(), message.clone())),
            _ => None,
        })
        .expect("the import failed");
    assert!(failure.0.contains("kick.wav"), "{failure:?}");
    assert!(failure.1.contains("audio"), "{failure:?}");

    // Nothing was written outside the project folder.
    assert!(
        std::fs::read_dir(outside.path()).unwrap().next().is_none(),
        "the audio was written outside the project folder"
    );
    // And the project itself has no stem.
    assert!(
        !project_dir.join("audio/kick.wav").exists(),
        "the copy is not in the project either"
    );
    rt.shutdown();
}

/// Every file of a folder, with its size, so a test can say that nothing changed.
fn tree(root: &Path) -> Vec<(PathBuf, u64)> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let size = std::fs::metadata(&path).unwrap().len();
                let name = path.strip_prefix(root).unwrap().to_path_buf();
                found.push((name, size));
            }
        }
    }
    found.sort();
    found
}

/// The import of an old project: the new project opens with the audio of the old one,
/// the report says what came along and what was left behind, and the old folder is
/// not touched.
#[test]
fn an_old_project_is_imported_and_the_report_says_what_was_left_behind() {
    let root = tempfile::tempdir().unwrap();
    // The old project, laid out as the Python version kept it.
    let old = root.path().join("old/Song");
    std::fs::create_dir_all(old.join("stems")).unwrap();
    std::fs::create_dir_all(old.join("warped")).unwrap();
    tone(&old.join("stems/kick.wav"), 44_100, 4_410);
    std::fs::write(old.join("beats.json"), "{}").unwrap();
    // A `regions.json` whose regions are placed by their anchors (`beats.json` above is
    // not tempo data): its count line joins the carried list, and it must not be counted
    // as an audio file in the summary.
    std::fs::write(
        old.join("regions.json"),
        r#"[{"id":"a","name":"Groove","start_beat":0,"end_beat":1,"stems":["kick.wav"],
        "anchor_start_seconds":0.0,"anchor_end_seconds":0.05}]"#,
    )
    .unwrap();
    std::fs::write(old.join("warped/kick.wav"), b"render").unwrap();
    let before = tree(&root.path().join("old"));

    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    let events = rt
        .execute(Command::ImportLegacyProject {
            source: old.clone(),
            parent: parent.clone(),
            sample_rate: SampleRate(48_000),
        })
        .unwrap();

    // The report says what came along and what stayed.
    let report = events
        .iter()
        .find_map(|event| match event {
            Event::LegacyReport { report, .. } => Some(report.clone()),
            _ => None,
        })
        .expect("the import reported what it carried over");
    // The report says what came along and what stayed: the audio file, plus the count
    // line of the converted regions — only the former is an audio file (the summary
    // below must still count one).
    assert_eq!(
        report.carried,
        vec!["kick.wav".to_owned(), "regions.json (1 region)".to_owned()]
    );
    assert!(
        report.skipped.iter().any(|item| item.item == "beats.json"),
        "{:?}",
        report.skipped
    );
    assert!(
        report
            .skipped
            .iter()
            .any(|item| item.item == "warped/ (1 file)"),
        "{:?}",
        report.skipped
    );

    // The panel shows the same thing.
    let lines = infamous_desktop::legacy::report_lines(&report);
    assert!(
        lines
            .iter()
            .any(|line| line.carried && line.text == "kick.wav"),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| !line.carried && line.text.starts_with("beats.json — ")),
        "{lines:?}"
    );
    assert_eq!(
        infamous_desktop::legacy::report_summary(&report),
        "1 audio file imported, 2 items left behind"
    );

    // The new project is there, and the stem arrives through the import job: it is
    // added and it comes with its audio prepared.
    assert!(parent.join("Song.infamous").is_dir());
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        seen.extend(rt.drain_jobs());
        if seen
            .iter()
            .any(|event| matches!(event, Event::StemAdded { .. }))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        seen.iter()
            .any(|event| matches!(event, Event::StemAdded { .. })),
        "the stem never arrived: {seen:?}"
    );
    let project = seen
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::ProjectChanged(project) => Some(project.clone()),
            _ => None,
        })
        .expect("the project changed");
    assert!(
        project.stems()[0].prepared.is_some(),
        "the imported stem has no audio: {project:?}"
    );

    // The old folder is unchanged.
    assert_eq!(before, tree(&root.path().join("old")));
    rt.shutdown();
}

/// The audio of a removed stem may only be deleted when the history that could bring the
/// stem back is really gone.
///
/// A failed open leaves the project that is open exactly as it was: its history is still
/// there, so the file of the removed stem must be there too.
#[test]
fn a_failed_open_keeps_the_audio_of_a_removed_stem() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("in")).unwrap();
    let wav = root.path().join("in/kick.wav");
    tone(&wav, 44_100, 44_100);
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject {
        name: ProjectName::new("Song").unwrap(),
        parent: parent.clone(),
        sample_rate: SampleRate(48_000),
    })
    .unwrap();
    rt.execute(Command::ImportStems(vec![wav])).unwrap();
    until(&mut rt, |e| {
        e.iter().any(|x| matches!(x, Event::StemAdded { .. }))
    });
    let project_dir = parent.join("Song.infamous");
    assert!(project_dir.join("audio/kick.wav").is_file());

    // The stem is taken out and the project is saved: it is clean now, so another project
    // may replace it.
    rt.execute(Command::RemoveStem(StemId(1))).unwrap();
    rt.execute(Command::SaveProject).unwrap();

    // The open of a damaged project fails.
    let broken = parent.join("Broken.infamous");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("project.json"), b"{\"format_version\": 1, \"na").unwrap();
    assert!(
        rt.execute(Command::OpenProject {
            path: broken,
            read_only: false,
        })
        .is_err(),
        "the damaged project cannot be opened"
    );

    // The audio of the removed stem is still there, and the undo brings the stem back.
    assert!(
        project_dir.join("audio/kick.wav").is_file(),
        "the audio of a removed stem must stay while an undo can bring it back"
    );
    let events = rt.execute(Command::Undo).unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::ProjectChanged(p) if p.stems().len() == 1)),
        "the undo brings the stem back: {events:?}"
    );
    rt.shutdown();
}

/// The work the user throws away must not be offered for recovery again: the autosave
/// that holds it goes with it, so the next open offers no recovery.
#[test]
fn a_discard_throws_the_autosave_away_and_the_recovery_is_not_offered_again() {
    let root = tempfile::tempdir().unwrap();
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject {
        name: ProjectName::new("Song").unwrap(),
        parent: parent.clone(),
        sample_rate: SampleRate(48_000),
    })
    .unwrap();
    let project_dir = parent.join("Song.infamous");

    // An edit, and the autosave that holds it.
    rt.execute(Command::SetSafetyLimiter(false)).unwrap();
    rt.execute(Command::Autosave).unwrap();
    wait_for_file(&project_dir.join("autosave/project.json"));

    // The user throws the work away.
    rt.execute(Command::CloseProject {
        discard_changes: true,
    })
    .unwrap();
    assert!(
        !project_dir.join("autosave").exists(),
        "the discarded work must not be offered again"
    );

    // The next open offers no recovery.
    let events = rt
        .execute(Command::OpenProject {
            path: project_dir,
            read_only: false,
        })
        .unwrap();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::RecoveryAvailable { .. })),
        "the discarded work must not be offered again: {events:?}"
    );
    rt.shutdown();
}

/// A reader is welcome and writes nothing: a read-only open must not create anything in
/// the project folder, and it must not fail because the folder cannot be written.
#[cfg(unix)]
#[test]
fn a_read_only_open_of_a_project_that_cannot_be_written_opens_and_writes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject {
        name: ProjectName::new("Song").unwrap(),
        parent: parent.clone(),
        sample_rate: SampleRate(48_000),
    })
    .unwrap();
    let project_dir = parent.join("Song.infamous");
    rt.execute(Command::CloseProject {
        discard_changes: false,
    })
    .unwrap();

    // The cache folder is gone and the folder of the project cannot be written.
    std::fs::remove_dir_all(project_dir.join("cache")).unwrap();
    std::fs::set_permissions(&project_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let opened = rt.execute(Command::OpenProject {
        path: project_dir.clone(),
        read_only: true,
    });
    std::fs::set_permissions(&project_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let events = opened.expect("a reader is welcome, even when the folder cannot be written");
    assert!(
        events.iter().any(|e| matches!(
            e,
            Event::ProjectOpened {
                read_only: true,
                ..
            }
        )),
        "{events:?}"
    );
    assert!(
        !project_dir.join("cache").exists(),
        "a reader writes nothing into the project folder"
    );
    rt.shutdown();
}

/// A read-only open of the project that is already open must not let go of its write
/// lock: the project is still open, and another instance must not write into it.
#[test]
fn a_read_only_open_of_the_open_project_keeps_the_write_lock() {
    let root = tempfile::tempdir().unwrap();
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject {
        name: ProjectName::new("Song").unwrap(),
        parent: parent.clone(),
        sample_rate: SampleRate(48_000),
    })
    .unwrap();
    let project_dir = parent.join("Song.infamous");

    // The very same folder is opened again, read-only.
    rt.execute(Command::OpenProject {
        path: project_dir.clone(),
        read_only: true,
    })
    .unwrap();

    // Another instance must still be refused: the app holds the project.
    let other = FolderRepository::new("0.11.0");
    let err = other
        .open(&project_dir, OpenMode::ReadWrite, false)
        .unwrap_err();
    assert!(matches!(err, StorageError::Locked { .. }), "{err:?}");
    rt.shutdown();
}

#[test]
fn build_with_a_corrupt_settings_file_starts_with_defaults_and_a_notice() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::under(root.path());
    std::fs::create_dir_all(paths.settings_file.parent().unwrap()).unwrap();
    std::fs::write(&paths.settings_file, "this is [not toml").unwrap();
    let rt = build(Options {
        paths,
        fake_audio: true,
        allow_third_party_override: None,
        writer: None,
    })
    .unwrap();
    assert_eq!(rt.settings, infamous_domain::AppSettings::default());
    assert!(
        rt.startup_notices
            .iter()
            .any(|n| n.contains("settings.toml")),
        "{:?}",
        rt.startup_notices
    );
    rt.shutdown();
}

/// The plugin catalogue's crash ledger is a shared, leased file: the app and the CLI open
/// the catalogue on the platform's own ledger, but a test run must not write into the
/// user's home — it uses `Paths::under`, so its ledger lies in the test's own folder.
#[test]
fn a_test_run_keeps_the_plugin_ledger_out_of_the_user_s_home() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::under(root.path());

    // Where the platform puts the ledger, and whether that folder is there already.
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .expect("HOME is set");
    let platform = PluginDirs::for_os(
        std::env::consts::OS,
        &home,
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .as_deref(),
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .as_deref(),
    )
    .expect("the platform has plugin folders");
    let user_dir = platform
        .state_file
        .parent()
        .expect("the ledger lives in a folder")
        .to_path_buf();
    let user_dir_existed = user_dir.exists();

    let rt = build(Options {
        paths,
        fake_audio: true,
        allow_third_party_override: None,
        writer: None,
    })
    .unwrap();

    // The catalogue wrote its ledger in the test's own folder ...
    assert_eq!(rt.plugin_state_file, rt.paths.plugin_state_file);
    assert!(
        rt.plugin_state_file.starts_with(root.path()),
        "{:?}",
        rt.plugin_state_file
    );
    // ... and not at the platform's place in the user's home.
    assert_ne!(rt.plugin_state_file, platform.state_file);
    // The ledger really was written there.
    assert!(
        rt.plugin_state_file.is_file(),
        "the catalogue wrote its ledger to {:?}",
        rt.plugin_state_file
    );
    // The user's own folder was not created by this build.
    assert_eq!(
        user_dir.exists(),
        user_dir_existed,
        "the build wrote into {}",
        user_dir.display()
    );
    rt.shutdown();
}
