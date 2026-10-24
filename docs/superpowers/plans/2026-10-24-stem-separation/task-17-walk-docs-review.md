# Task 17 — Headless walk, docs, packaging and the sub-project 8 review

> Task 17 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> Runs last, after every other task is `done` and `mise run rs-check` plus
> `mise run desktop-headless` are green.
>
> **Depends on:** all · **Can run in parallel with:** none · **Shared files:** `README.md`,
> `ARCHITECTURE.md`, `xtask/src/package.rs`, `apps/desktop/tests/headless.rs`

**Files:**
- Modify: `apps/desktop/tests/headless.rs`, `xtask/src/package.rs`, `ARCHITECTURE.md`, `README.md`
- Create: `docs/superpowers/reviews/2026-10-24-subproject-8-stem-separation-review.md`

- [ ] **Step 1: The opt-in headless walk**

The real helper and the real weights are needed, so the walk is `#[ignore]` and reads them from the
environment (Task 14's `INFAMOUS_SEPARATE_HELPER`, Task 1's `INFAMOUS_SEPARATION_WEIGHTS`). It is the
only test that runs the whole chain the user runs.

```rust
#[test]
#[ignore = "needs the real helper and weights: INFAMOUS_SEPARATE_HELPER, INFAMOUS_SEPARATION_WEIGHTS"]
fn a_stem_is_separated_into_four_undoable_stems() {
    let Ok(weights) = std::env::var("INFAMOUS_SEPARATION_WEIGHTS") else { return };
    assert!(std::path::Path::new(&weights).is_file(), "the walk needs the real weights");
    let root = tempfile::tempdir().unwrap();
    // The store looks in `<cache>/models/`; `Paths::under` puts the cache in `<root>/cache`.
    std::fs::create_dir_all(root.path().join("cache/models")).unwrap();
    std::fs::copy(&weights, root.path().join("cache/models/htdemucs.safetensors")).unwrap();

    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject { name: ProjectName::new("Song").unwrap(), parent,
        sample_rate: SampleRate(48_000) }).unwrap();
    rt.execute(Command::ImportStems(vec![write_mix(root.path())])).unwrap();   // 4 s stereo
    until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::StemAdded { .. })));
    let source = rt.execute(Command::GetProject).unwrap().iter().find_map(|e| match e {
        Event::ProjectOpened { project, .. } => Some(project.stems().next().unwrap().id), _ => None,
    }).unwrap_or(StemId(1));

    let events = rt.execute(Command::SeparateStem { stem: source, allow_model_download: false }).unwrap();
    assert!(matches!(&events[0], Event::JobStarted { kind, .. } if *kind == JobKind::SEPARATE));
    let events = until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::JobFinished(_))));
    assert!(events.iter().any(|e| matches!(e, Event::JobStatus { text, .. } if text.contains("Verifying"))));

    let added: Vec<_> = events.iter().filter_map(|e| match e {
        Event::StemAdded { stem } => Some(*stem), _ => None }).collect();
    assert_eq!(added.len(), 4, "drums, bass, vocals and other");
    assert_eq!(events.iter().filter(|e| matches!(e, Event::ProjectChanged(_))).count(), 1);
    for stem in &added { /* its `audio/` file exists and its cache entry has four peaks? */ }

    // One undo takes all four away and leaves the source.
    let project = /* the project from the last ProjectChanged */;
    rt.execute(Command::Undo).unwrap();
    let project = /* the project after the undo */;
    assert_eq!(project.stems().count(), 1);

    // Save, reopen: the four stems are in the file.
    rt.execute(Command::SaveProject).unwrap();
    rt.execute(Command::CloseProject { discard_changes: false }).unwrap();
    rt.execute(Command::OpenProject { path: parent.join("Song.infamous"), read_only: false }).unwrap();
    assert_eq!(/* the reopened project's stems */.count(), 5);
    rt.shutdown();
}
```

Fill the helper accessors (`GetProject`, the project from an event, the reopened count) with the
patterns the neighbouring walks already use — the assertions are the contract, not the accessor
names. `write_mix` is a small hound writer (two detuned saws + noise), reused by the helper's smoke
test if convenient.

Run (release helper, ~1–2 minutes per 4 s of audio):

```bash
cargo build -p infamous-separate --release
INFAMOUS_SEPARATE_HELPER=$PWD/target/release/infamous-separate \
INFAMOUS_SEPARATION_WEIGHTS=/tmp/opencode/htdemucs.safetensors \
  cargo test -p infamous-desktop --test headless -- --ignored a_stem_is_separated --nocapture
```

Expect PASS. If it fails, the failure is in the chain, not the test: record it and fix the task file
that owns the broken seam (this walk exists to find exactly that).

- [ ] **Step 2: Package the helper**

`xtask/src/package.rs`'s `tool_build_args`: add `"-p", "infamous-separate"` beside the other
packages (it is a binary of its own, so `-p` alone builds it; no `--bin` needed). Extend the existing
test:

```rust
assert!(joined.contains("-p infamous-separate"), "the release must ship the separation helper: {joined}");
```

Then verify a release dist really contains it (slow, one-off):

```bash
cargo xtask dist --profile release 2>&1 | tail -5
ls -l target/release/infamous-separate target/release/infamous-audio
```

`cargo xtask package` in debug now builds Burn too; note the cost in `package.rs`'s doc comment.
`apps/separate` **stays out of `default-members`** — confirm with
`cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print([p["name"] for p in json.load(sys.stdin)["packages"] if "infamous-separate" in p["name"]])'`
and `cargo tree -p infamous-desktop --no-default-features -e normal | grep -c demucs` → `0`.

- [ ] **Step 3: Documentation**

`ARCHITECTURE.md` — the crate tree gains `infamous-adapter-separation` and `infamous-separate`; a new
section: *Stem separation* — the two ports, why the GPU work is a child process in its own group (a
driver crash is a failed job, not a dead app), the protocol (four JSON line kinds, `HELPER_PROTOCOL`,
the two watchdogs, the stdout/stderr caps), the weights pipeline (our release asset, sha256, consent
marker, quarantine, `.part`, cache folder per platform), the job's phases and percentages, the four
stems in one edit, the 600 s cap and the memory cost (~550 MB at 3 min, ~1.8 GB at 10 min), and the
build requirement: the helper is built with wgpu on the release machine; `--features cpu` is for CI
and the opt-in smoke test only.

`README.md` — a **Separate a stem into four** section: where the `⋯` menu is, what the consent
dialog states (size, licence, source) and that the model is downloaded once and kept, how the four
stems arrive (one undo step), the 10-minute limit, that the GPU work runs in a helper process, and
what happens when it fails (the project is untouched). Mention the opt-in smoke test and the helper
build in the developer section.

- [ ] **Step 4: The review**

Dispatch fresh reviewers on the branch diff, `shared-constraints.md` and the spec. Ask for findings
by category, with file:line, and no style nits. The seven review focuses of `shared-constraints.md`
are the checklist: (1) app survives a GPU crash, (2) all-four-or-none, (3) no silent download,
(4) one undo step and the source untouched, (5) no frozen bar, (6) the cap, (7) no 84 MB surprise.
Plus: the helper is absent from the default build, `cargo deny check` passes with the git dependency,
the `Reject` paths never leave a temp folder, and the UI never starts a download by itself.

Write `docs/superpowers/reviews/2026-10-24-subproject-8-stem-separation-review.md`: what was
reviewed, the findings table with their fixes, and the residual risks (the weights licence, the
driver/GPU variability, the CPU fallback that is not in this sub-project, the undo leak shared with
undone imports).

- [ ] **Step 5: Everything green, and commit**

```bash
mise run rs-check
mise run desktop-headless
cargo test -p infamous-separate
cargo deny check
cargo xtask arch-check
git add apps/desktop/tests/headless.rs xtask/src/package.rs ARCHITECTURE.md README.md \
        docs/superpowers/reviews/2026-10-24-subproject-8-stem-separation-review.md
git commit -m "docs(stem-separation): the walk, the docs and the review"
```

## Report

Say which review findings were fixed here and which were deferred, whether the walk passed with wgpu,
whether `xtask dist` shipped the helper, and confirm `rs-check`, `desktop-headless`, the adapter
tests and `cargo deny check` are green.
