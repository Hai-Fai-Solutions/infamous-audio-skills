# Task 17 — Headless walks, docs, packaging and the sub-project 8 review

> Task 17 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> Runs last, after every other task is `done` and `mise run rs-check` plus
> `mise run desktop-headless` are green.
>
> **Depends on:** all · **Can run in parallel with:** none · **Shared files:** `README.md`,
> `ARCHITECTURE.md`, `THIRD_PARTY.md`, `xtask/src/package.rs`, `apps/desktop/tests/headless.rs`

**Files:**
- Modify: `apps/desktop/tests/headless.rs`, `xtask/src/package.rs`, `ARCHITECTURE.md`, `README.md`,
  `THIRD_PARTY.md`
- Create: `docs/superpowers/reviews/2026-10-24-subproject-8-stem-separation-review.md`

- [ ] **Step 1: The walk CI runs — import, separate, four strips, one undo**

No weights are needed: Task 14's `Options.separation` takes the two application fakes, so the walk
drives the whole desktop chain — command, session, job thread, ports, importer, model, mixer strips —
with only the process boundary replaced. That boundary has its own tests: Tasks 8 and 9 run real
shell-script helpers. A fake *process* here is impossible, not lazy: the store hashes the weights
against a compile-time pin, and no test can fabricate an 84 MB file with that hash.

The fake separator copies the source WAV to each of the four paths, so the four imports really decode
audio and really get peaks:

```rust
/// The four stems: the fake "helper" writes a real WAV at each path, so the imports and the
/// peaks after them are real work.
fn four_copies(request: &SeparationRequest) -> Result<Vec<SeparatedStem>, SeparationError> {
    StemKind::ALL
        .into_iter()
        .map(|kind| {
            let path = request.out_dir.join(format!("{}.wav", kind.as_str()));
            std::fs::copy(&request.source, &path)
                .map_err(|error| SeparationError::Protocol { message: error.to_string() })?;
            Ok(SeparatedStem { kind, path })
        })
        .collect()
}

/// Ticks the pump until `done`, then fails with the jobs that were still running.
fn within(pump: &mut Pump, what: &str, done: impl Fn(&AppModel) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        pump.tick();
        if done(pump.model()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{what} did not arrive; jobs: {:?}", pump.model().jobs);
}

/// **A stem becomes four strips, and one undo takes them away.**
#[test]
fn a_separation_reaches_four_strips_and_undoes_in_one_step() {
    let root = tempfile::tempdir().unwrap();
    let runtime = build(Options {
        paths: Paths::under(root.path()),
        fake_audio: true,
        allow_third_party_override: None,
        writer: None,
        separation: Some((
            Arc::new(FakeStemSeparator::new(four_copies)),
            Arc::new(FakeSeparationModels::ready(root.path())),
        )),
    })
    .unwrap();
    let mut pump = Pump::new(runtime, AppModel::new(AppSettings::default()), Box::new(SystemClock));

    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    pump.run_with_events(Command::NewProject {
        name: ProjectName::new("Song").unwrap(),
        parent,
        sample_rate: SampleRate(48_000),
    })
    .expect("a new project");

    let mix = root.path().join("in/mix.wav");
    std::fs::create_dir_all(mix.parent().unwrap()).unwrap();
    tone(&mix, 48_000, 48_000); // one second
    pump.run_with_events(Command::ImportStems(vec![mix.clone()]))
        .expect("an import is accepted");
    within(&mut pump, "the source strip", |model| model.strips.len() == 1);

    let source = pump.model().strips[0].id;
    pump.run_with_events(Command::SeparateStem { stem: source, allow_model_download: true })
        .expect("the command is accepted");
    within(&mut pump, "four strips", |model| model.strips.len() == 5);

    let names: Vec<&str> = pump.model().strips.iter().skip(1).map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["mix - drums", "mix - bass", "mix - vocals", "mix - other"]);
    assert!(
        pump.model().strips.iter().skip(1).all(|strip| strip.has_audio),
        "the four strips have files, not only rows"
    );
    assert_eq!(pump.model().strips[0].name, "mix", "the source is untouched");

    pump.run_with_events(Command::Undo).expect("undo");
    within(&mut pump, "one strip after undo", |model| model.strips.len() == 1);
    assert_eq!(pump.model().jobs.len(), 0, "nothing is left running");
}
```

Imports the test needs at the top of `headless.rs` (besides what it already has):
`std::sync::Arc`, `infamous_application::fakes::{FakeSeparationModels, FakeStemSeparator}`,
`infamous_application::separation_ports::{SeparatedStem, SeparationError, SeparationRequest, StemKind}`,
`infamous_domain::AppSettings`, `infamous_desktop::model::AppModel`,
`infamous_desktop::pump::{Pump, SystemClock}`, and `ProjectName`/`SampleRate` (already there).

- [ ] **Step 2: The opt-in walk with the real helper and the real weights**

The real helper is a process and the real weights are 84 MB, so this one is `#[ignore]` and reads both
from the environment. It is the only test that runs the chain the user runs. Note the two variables
differ: `INFAMOUS_SEPARATION_WEIGHTS` is **only** this test's input (it copies the file into the
sandbox cache); `INFAMOUS_SEPARATE_HELPER` is the app's own override, read by `lib.rs::start` — but
this walk builds `Options` directly, so it sets `paths.separate_helper` itself.

```rust
/// The app over `root`, with the real helper: `Paths::under` keeps every file in the sandbox.
fn separation_runtime(root: &Path, helper: &Path) -> Runtime {
    let mut paths = Paths::under(root);
    paths.separate_helper = Some(helper.to_path_buf());
    build(Options {
        paths,
        fake_audio: true,
        allow_third_party_override: None,
        writer: None,
        separation: None,
    })
    .unwrap()
}

/// The project the last event carries (both variants carry a `Box<Project>`, `event.rs:79`, `:122`).
fn project_of(events: &[Event]) -> &Project {
    events
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::ProjectOpened { project, .. } => Some(project.as_ref()),
            Event::ProjectChanged(project) => Some(project.as_ref()),
            _ => None,
        })
        .expect("an event carries the project")
}

#[test]
#[ignore = "needs the real helper and weights: INFAMOUS_SEPARATE_HELPER, INFAMOUS_SEPARATION_WEIGHTS"]
fn a_stem_is_separated_into_four_undoable_stems() {
    // `#[ignore]` is the opt-in: a missing variable is a failure, not a skip.
    let helper = std::env::var("INFAMOUS_SEPARATE_HELPER")
        .expect("set INFAMOUS_SEPARATE_HELPER to target/release/infamous-separate");
    let helper = PathBuf::from(helper);
    assert!(helper.is_file(), "{} is not a file", helper.display());
    let weights = std::env::var("INFAMOUS_SEPARATION_WEIGHTS")
        .expect("set INFAMOUS_SEPARATION_WEIGHTS to the real htdemucs.safetensors");
    assert!(Path::new(&weights).is_file());

    let root = tempfile::tempdir().unwrap();
    // The store looks in `<cache>/models/`; `Paths::under` puts the cache in `<root>/cache`.
    std::fs::create_dir_all(root.path().join("cache/models")).unwrap();
    std::fs::copy(&weights, root.path().join("cache/models/htdemucs.safetensors")).unwrap();

    let mut rt = separation_runtime(root.path(), &helper);
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject {
        name: ProjectName::new("Song").unwrap(),
        parent: parent.clone(),
        sample_rate: SampleRate(48_000),
    })
    .unwrap();
    let mix = root.path().join("in/mix.wav");
    std::fs::create_dir_all(mix.parent().unwrap()).unwrap();
    tone(&mix, 44_100, 44_100 * 4);
    rt.execute(Command::ImportStems(vec![mix])).unwrap();
    let events = until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::StemAdded { .. })));
    let source = events
        .iter()
        .find_map(|e| match e {
            Event::StemAdded { stem } => Some(*stem),
            _ => None,
        })
        .unwrap();

    // The weights are present, so this is verify-only: no consent needed, no network.
    let events = rt
        .execute(Command::SeparateStem { stem: source, allow_model_download: false })
        .unwrap();
    assert!(matches!(&events[0], Event::JobStarted { kind, .. } if *kind == JobKind::SEPARATE));
    // A cold wgpu run is minutes: the file's generic `until` (ten seconds) is not enough.
    let events = until_within(&mut rt, Duration::from_secs(600), |e| {
        e.iter().any(|x| matches!(x, Event::JobFinished(_) | Event::JobFailed { .. }))
    });
    assert!(events.iter().any(|e| matches!(e, Event::JobFinished(_))), "{events:?}");
    assert!(events.iter().all(|e| !matches!(e, Event::JobFailed { .. })));
    assert!(
        events.iter().any(|e| matches!(
            e,
            Event::JobStatus { text, .. } if text.to_lowercase().contains("model")
        )),
        "the verify phase was announced"
    );

    let added: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::StemAdded { stem } => Some(*stem),
            _ => None,
        })
        .collect();
    assert_eq!(added.len(), 4, "drums, bass, vocals and other");
    assert_eq!(
        events.iter().filter(|e| matches!(e, Event::ProjectChanged(_))).count(),
        1,
        "four stems, one edit"
    );
    let project = project_of(&events);
    assert_eq!(project.stems().len(), 5);
    let names: Vec<&str> = project.stems().iter().skip(1).map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["mix - drums", "mix - bass", "mix - vocals", "mix - other"], "{names:?}");
    for stem in &added {
        assert!(
            project.stem(*stem).unwrap().source.audio_file.is_some(),
            "the file was imported, not only prepared"
        );
    }
    // One peaks job per stem, all done before the walk goes on.
    until_within(&mut rt, Duration::from_secs(60), |e| {
        e.iter().filter(|x| matches!(x, Event::PeaksReady { .. })).count() >= 4
    });

    // One undo takes all four away; one redo brings them back.
    let events = rt.execute(Command::Undo).unwrap();
    assert_eq!(project_of(&events).stems().len(), 1, "four stems, one undo step");
    let events = rt.execute(Command::Redo).unwrap();
    assert_eq!(project_of(&events).stems().len(), 5);

    // Save, close, reopen: the four stems are in the file (an open starts a new history).
    rt.execute(Command::SaveProject).unwrap();
    rt.execute(Command::CloseProject { discard_changes: false }).unwrap();
    let events = rt
        .execute(Command::OpenProject {
            path: parent.join("Song.infamous"),
            read_only: false,
        })
        .unwrap();
    assert_eq!(project_of(&events).stems().len(), 5, "four stems survived the save");
    until_within(&mut rt, Duration::from_secs(60), |e| {
        e.iter().filter(|x| matches!(x, Event::StemReady { .. })).count() >= 5
    });
    rt.shutdown();
}

/// `until` with the walk's own deadline (the file's helper is ten seconds; a GPU run is not).
fn until_within(rt: &mut Runtime, budget: Duration, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
    let mut all = Vec::new();
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        all.extend(rt.drain_jobs());
        if done(&all) {
            return all;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out after {budget:?}; saw {all:?}");
}
```

Run it (the helper is built with wgpu — its default features — by Task 2's `helper-check`):

```bash
cargo build -p infamous-separate --release
INFAMOUS_SEPARATE_HELPER=$PWD/target/release/infamous-separate \
INFAMOUS_SEPARATION_WEIGHTS=/tmp/opencode/htdemucs.safetensors \
  cargo test -p infamous-desktop --test headless -- --ignored a_stem_is_separated --nocapture
```

Expect PASS in a few minutes. If it fails, the chain is broken: record it and fix the task file that
owns the broken seam (this walk exists to find exactly that).

- [ ] **Step 3: Package the helper**

`xtask/src/package.rs`'s `tool_build_args` (`package.rs:286`) builds `infamous-audio` and the scan
helper by `-p`/`--bin`. Add the separation helper the same way:

```rust
        "-p",
        "infamous-separate",
        "--bin",
        "infamous-separate",
```

and extend the existing test:

```rust
assert!(joined.contains("-p infamous-separate"),
        "the release must ship the separation helper: {joined}");
assert!(joined.contains("--bin infamous-separate"), "{joined}");
```

`cargo xtask package` now builds Burn in debug too; say so in `package.rs`'s doc comment, and say
that the helper is built with its default features (`wgpu`) on purpose — `--features cpu` is for CI
and the opt-in smoke test, never for a release.

Then verify a release dist really contains it (slow, one-off):

```bash
cargo xtask dist --profile release 2>&1 | tail -5
ls -l target/release/infamous-separate target/release/infamous-audio
```

`apps/separate` **stays out of `default-members`**, and the everyday desktop build must stay free of
Burn:

```bash
cargo metadata --no-deps --format-version 1 \
  | python3 -c 'import json,sys; m=json.load(sys.stdin); print(m["workspace_default_members"])'
# the list must not contain "infamous-separate"
cargo tree -p infamous-desktop -e normal | grep -c demucs   # prints 0
```

- [ ] **Step 4: Documentation**

`ARCHITECTURE.md` — the crate tree gains `infamous-adapter-separation` and `infamous-separate`; a new
section, *Stem separation*: the two ports; why the GPU work is a child process in its own group (a
driver crash is a failed job, not a dead app); the protocol (four JSON line kinds, `HELPER_PROTOCOL`,
the two watchdogs, the stdout/stderr caps); the weights pipeline (our release asset, sha256, the
consent marker, quarantine, `.part`, the per-platform cache folder); the job's phases and percentages;
the four stems in one edit; the 600 s cap and the memory cost (~550 MB at 3 min, ~1.8 GB at 10 min);
and the build requirement: the helper is built with wgpu on the release machine, `--features cpu` is
for CI and the opt-in smoke test only.

`README.md` — a **Separate a stem into four** section: where the `⋯` menu is; what the consent panel
states (size, licence, source URL, cache folder); that the model is downloaded once and kept; how the
four stems arrive (one undo step); the 10-minute limit; that the GPU work runs in a helper process;
and what happens when it fails (the project is untouched). In the developer section: the opt-in smoke
test (`cargo test -p infamous-separate -- --ignored`), `mise run helper-check`, and where the weights
come from.

`THIRD_PARTY.md` — the entry Task 1 added: the `demucs-rs` commit, the HTDemucs v4 weights (the
licence Task 1 recorded, **separately** from the code's), and the release asset's sha256.

- [ ] **Step 5: The review**

Dispatch fresh reviewers on the branch diff, `shared-constraints.md` and the spec. Ask for findings by
category, with file:line, no style nits. The seven focuses are the checklist: (1) the app survives a
GPU crash, (2) all-four-or-none, (3) no silent download, (4) one undo step and the source untouched,
(5) no frozen bar, (6) the cap, (7) no 84 MB surprise. Plus: the helper is absent from the default
build; `cargo deny check` passes with the git dependency; every refusal path leaves no temp folder;
and the UI never starts a download by itself.

Review the diff, not the plan files: by now the code is the truth, so wherever the code and a task
file disagree, the task file is wrong.

Write `docs/superpowers/reviews/2026-10-24-subproject-8-stem-separation-review.md`: what was reviewed,
the findings table with their fixes, and the residual risks — the weights licence decision from Task 1
and any conditions it came with, driver/GPU variability, the CPU fallback that is not in this
sub-project, the undo leak shared with undone imports, that a second separation waits for the first
rather than queueing, and that the desktop walk replaces the process with ports (the process is the
adapter's own shell-script tests).

- [ ] **Step 6: Everything green, and commit**

```bash
mise run rs-check
mise run helper-check
mise run desktop-headless
cargo test -p infamous-separate
cargo deny check
cargo xtask arch-check
git add apps/desktop/tests/headless.rs xtask/src/package.rs ARCHITECTURE.md README.md \
        THIRD_PARTY.md docs/superpowers/reviews/2026-10-24-subproject-8-stem-separation-review.md
git commit -m "docs(stem-separation): the walks, the docs and the review"
```

## Report

Say which review findings were fixed here and which were deferred, whether the fake walk and the
opt-in walk passed (and how long a 4 s wgpu separation took), whether `xtask dist` shipped the helper,
and confirm `rs-check`, `helper-check`, `desktop-headless`, the adapter tests and `cargo deny check`
are green.
