# Task 17 — Headless walk, docs, packaging and the sub-project 8 review

> Task 17 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> Runs last, after every other task is `done` and `mise run rs-check` plus
> `mise run desktop-headless` are green.
>
> **Depends on:** all · **Can run in parallel with:** none · **Shared files:** `README.md`,
> `ARCHITECTURE.md`, `THIRD_PARTY.md`, `xtask/src/package.rs`, `apps/desktop/tests/headless.rs`

**Files:**
- Modify: `apps/desktop/tests/headless.rs`, `xtask/src/package.rs`, `ARCHITECTURE.md`, `README.md`
- Create: `docs/superpowers/reviews/2026-10-24-subproject-8-stem-separation-review.md`

- [ ] **Step 1: The opt-in headless walk**

The real helper and the real weights are needed, so the walk is `#[ignore]` and reads them from the
environment. It is the only test that runs the whole chain the user runs. Note the two environment
variables differently: `INFAMOUS_SEPARATION_WEIGHTS` is **only** this test's input (it copies the file
into the sandbox cache); `INFAMOUS_SEPARATE_HELPER` is the app's own override, read by `lib.rs::start`
— but the walk builds `Options` directly, so it must set `paths.separate_helper` itself.

```rust
/// The app over `root`, with the real helper: `Paths::under` keeps every file in the sandbox.
fn separation_runtime(root: &Path, helper: &Path) -> Runtime {
    let mut paths = Paths::under(root);
    paths.separate_helper = Some(helper.to_path_buf());
    build(Options { paths, fake_audio: true, allow_third_party_override: None, writer: None }).unwrap()
}

/// The project the last event carries (`Box<Project>` in both variants).
fn project_of(events: &[Event]) -> &Project {
    events.iter().rev().find_map(|event| match event {
        Event::ProjectOpened { project, .. } => Some(project.as_ref()),
        Event::ProjectChanged(project) => Some(project.as_ref()),
        _ => None,
    }).expect("an event carries the project")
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
    rt.execute(Command::NewProject { name: ProjectName::new("Song").unwrap(), parent: parent.clone(),
        sample_rate: SampleRate(48_000) }).unwrap();
    // `tone` (this file's writer) at 44.1 kHz for four seconds: the walk's input.
    let mix = root.path().join("in/mix.wav");
    std::fs::create_dir_all(mix.parent().unwrap()).unwrap();
    tone(&mix, 44_100, 44_100 * 4);
    rt.execute(Command::ImportStems(vec![mix])).unwrap();
    let events = until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::StemAdded { .. })));
    let source = events.iter().find_map(|e| match e {
        Event::StemAdded { stem } => Some(*stem), _ => None }).unwrap();

    let events = rt.execute(Command::SeparateStem { stem: source, allow_model_download: false }).unwrap();
    assert!(matches!(&events[0], Event::JobStarted { kind, .. } if *kind == JobKind::SEPARATE));
    // A cold wgpu run is minutes: the generic `until` (ten seconds) is not enough here.
    let events = until_within(&mut rt, Duration::from_secs(600), |e| {
        e.iter().any(|x| matches!(x, Event::JobFinished(_) | Event::JobFailed { .. }))
    });
    assert!(events.iter().any(|e| matches!(e, Event::JobFinished(_))), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::JobStatus { text, .. }
        if text.to_lowercase().contains("model"))), "the download/verify phase was announced");
    assert!(events.iter().all(|e| !matches!(e, Event::JobFailed { .. })));

    let added: Vec<_> = events.iter().filter_map(|e| match e {
        Event::StemAdded { stem } => Some(*stem), _ => None }).collect();
    assert_eq!(added.len(), 4, "drums, bass, vocals and other");
    assert_eq!(events.iter().filter(|e| matches!(e, Event::ProjectChanged(_))).count(), 1,
               "four stems, one edit");
    let project = project_of(&events);
    assert_eq!(project.stems().len(), 5);
    let names: Vec<&str> = project.stems().iter().skip(1).map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["mix - drums", "mix - bass", "mix - vocals", "mix - other"], "{names:?}");
    for stem in &added {
        let view = project.stem(*stem).unwrap();
        assert!(view.source.audio_file.is_some(), "the file was imported, not only prepared");
    }
    // The four peaks jobs finish before the walk goes on (one per stem).
    until_within(&mut rt, Duration::from_secs(60), |e| {
        e.iter().filter(|x| matches!(x, Event::PeaksReady { .. })).count() >= 4
    });

    // Save, reopen: the four stems are in the file.
    rt.execute(Command::SaveProject).unwrap();
    rt.execute(Command::CloseProject { discard_changes: false }).unwrap();
    let events = rt.execute(Command::OpenProject {
        path: parent.join("Song.infamous"), read_only: false }).unwrap();
    assert_eq!(project_of(&events).stems().len(), 5, "four stems survived the save");
    until_within(&mut rt, Duration::from_secs(60), |e| {
        e.iter().filter(|x| matches!(x, Event::StemReady { .. })).count() >= 5
    });

    // One undo takes all four away and leaves the source.
    let events = rt.execute(Command::Undo).unwrap();
    assert_eq!(project_of(&events).stems().len(), 1, "four stems, one undo step");
    // Undo leaves the `audio/` files: the leak undone imports share (spec S11, documented).
    rt.shutdown();
}

/// `until` with the walk's own deadline (the file's helper is ten seconds; a GPU run is not).
fn until_within(rt: &mut Runtime, budget: Duration, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
    let mut all = Vec::new();
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        all.extend(rt.drain_jobs());
        if done(&all) { return all; }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out after {budget:?}; saw {all:?}");
}
```

Both variants carry a `Box<Project>` (`event.rs:79`, `:122`), which is why `project_of` borrows out of
the event slice rather than owning: the slice outlives every assertion in the walk.

Run (the helper is built with wgpu — the default features — by Task 2's `helper-check`):

```bash
cargo build -p infamous-separate --release
INFAMOUS_SEPARATE_HELPER=$PWD/target/release/infamous-separate \
INFAMOUS_SEPARATION_WEIGHTS=/tmp/opencode/htdemucs.safetensors \
  cargo test -p infamous-desktop --test headless -- --ignored a_stem_is_separated --nocapture
```

Expect PASS (a few minutes). If it fails, the failure is in the chain, not the test: record it and fix
the task file that owns the broken seam (this walk exists to find exactly that).

- [ ] **Step 2: Package the helper**

`xtask/src/package.rs`'s `tool_build_args`: add `"-p", "infamous-separate"` beside the other
packages (it is a binary of its own, so `-p` alone builds it; no `--bin` needed). Extend the existing
test:

```rust
assert!(joined.contains("-p infamous-separate"),
        "the release must ship the separation helper: {joined}");
```

`cargo xtask package` in debug now builds Burn too; note the cost in `package.rs`'s doc comment, and
say that the helper is built with its default features (`wgpu`) on purpose — `--features cpu` is for
CI and the opt-in smoke test, never for a release.

Then verify a release dist really contains it (slow, one-off):

```bash
cargo xtask dist --profile release 2>&1 | tail -5
ls -l target/release/infamous-separate target/release/infamous-audio
```

`apps/separate` **stays out of `default-members`** — confirm with

```bash
cargo metadata --no-deps --format-version 1 \
  | python3 -c 'import json,sys; m=json.load(sys.stdin); print(m["workspace_default_members"])'
```

(the list must not contain `infamous-separate`), and the everyday desktop build must stay free of
Burn:

```bash
cargo tree -p infamous-desktop -e normal | grep -c demucs   # prints 0
```

- [ ] **Step 3: Documentation**

`ARCHITECTURE.md` — the crate tree gains `infamous-adapter-separation` and `infamous-separate`; a new
section: *Stem separation* — the two ports, why the GPU work is a child process in its own group (a
driver crash is a failed job, not a dead app), the protocol (four JSON line kinds, `HELPER_PROTOCOL`,
the two watchdogs, the stdout/stderr caps), the weights pipeline (our release asset, sha256, consent
marker, quarantine, `.part`, cache folder per platform), the job's phases and percentages, the four
stems in one edit, the 600 s cap and the memory cost (~550 MB at 3 min, ~1.8 GB at 10 min), and the
build requirement: the helper is built with wgpu on the release machine; `--features cpu` is for CI
and the opt-in smoke test only.

`README.md` — a **Separate a stem into four** section: where the `⋯` menu is, what the consent panel
states (size, licence, source URL), that the model is downloaded once and kept, how the four stems
arrive (one undo step), the 10-minute limit, that the GPU work runs in a helper process, and what
happens when it fails (the project is untouched). In the developer section: the opt-in smoke test
(`cargo test -p infamous-separate -- --ignored`), `mise run helper-check`, and where the weights come
from.

`THIRD_PARTY.md` — the entry Task 1 added: the demucs-rs commit, the HTDemucs v4 weights (the licence
Task 1 recorded, separately from the code), and the release asset's sha256.

- [ ] **Step 4: The review**

Dispatch fresh reviewers on the branch diff, `shared-constraints.md` and the spec. Ask for findings
by category, with file:line, and no style nits. The seven review focuses of `shared-constraints.md`
are the checklist: (1) the app survives a GPU crash, (2) all-four-or-none, (3) no silent download,
(4) one undo step and the source untouched, (5) no frozen bar, (6) the cap, (7) no 84 MB surprise.
Plus: the helper is absent from the default build, `cargo deny check` passes with the git dependency,
every refusal path leaves no temp folder, and the UI never starts a download by itself.

Review the diff, not the plan files: by now the code is the truth, so wherever the code and a task
file disagree, the task file is wrong.

Write `docs/superpowers/reviews/2026-10-24-subproject-8-stem-separation-review.md`: what was
reviewed, the findings table with their fixes, and the residual risks (the weights licence decision
from Task 1 and whether it came with conditions, the driver/GPU variability, the CPU fallback that is
not in this sub-project, the undo leak shared with undone imports, and that a second separation waits
for the first rather than queueing).

- [ ] **Step 5: Everything green, and commit**

```bash
mise run rs-check
mise run helper-check
mise run desktop-headless
cargo test -p infamous-separate
cargo deny check
cargo xtask arch-check
git add apps/desktop/tests/headless.rs xtask/src/package.rs ARCHITECTURE.md README.md \
        THIRD_PARTY.md docs/superpowers/reviews/2026-10-24-subproject-8-stem-separation-review.md
git commit -m "docs(stem-separation): the walk, the docs and the review"
```

## Report

Say which review findings were fixed here and which were deferred, whether the walk passed with wgpu
(and how long a 4 s separation took), whether `xtask dist` shipped the helper, and confirm `rs-check`,
`helper-check`, `desktop-headless`, the adapter tests and `cargo deny check` are green.
