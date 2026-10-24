# Stem Separation — separate a mix into four stems (sub-project 8)

**Date:** 2026-10-24 · **Branch:** `design/stem-separation` (from `design/rust-rewrite`) · **Status:** approved 2026-10-24; plan next
**Depends on:** sub-project 4 (app shell, merged into `design/rust-rewrite`), and through it sub-projects 1–3.
**Not blocked by 6a/6b:** this sub-project adds two new crates and touches no file they rewrite.
**Plan:** `plans/2026-10-24-stem-separation/` (written after this spec is reviewed).
**Supersedes:** the Python-era `2026-10-06-stem-separation-design.md`. Its PyInstaller/torch helper, signed
manifest and helper auto-download are replaced by a bundled Rust helper (S2) — only the *weights* are downloaded.

## Goal

Milestone M4 "Split it": the user takes a mix that is already a stem in the project, and the app
separates it into the four HTDemucs v4 stems — drums, bass, vocals, other — which land in the project
as ordinary, undoable stems, ready for the mixer, the editor, tempo analysis and everything after.

No audio or project data leaves the machine. The source stem is never modified.

## Scope

In:

- A **background job** that separates one stem's audio into four stems and imports them into the project.
- A **bundled helper binary** (`infamous-separate`) built from `demucs-core`, spawned as a subprocess and
  killed as a process group on cancel.
- The **`htdemucs` four-stem model only**, as a **safetensors file we convert and host ourselves**, with a
  pinned sha256, a first-use **consent dialog**, and a verified download.
- **Progress, status text and cancel** through `JobRunner`/`CancelToken`/`JobContext`; one new
  `JobStatus` event carries "Downloading model 34 %" and "Preparing GPU (first run)".
- The result as **one undo step** and four `StemAdded` events.
- A **10-minute source cap**, checked before any GPU work.
- Desktop entry point: **"Separate into stems…"** in a new per-strip popup (section 6).

Out (named so nobody builds them by accident):

- **Removal / "minus X" backing tracks.** Cheap follow-up: it is the sum of the other three stems.
- **`htdemucs_6s` (guitar, piano) and `htdemucs_ft` (fine-tuned).** `demucs-core` supports both; adding them
  is a model-registry and UI change, not an architecture change.
- **A release CPU fallback.** The helper ships wgpu-only; the `cpu` feature exists for CI and smoke tests.
- **Model version management**: update banners, rollback, a settings page, mirrors, an offline switch.
- **A CLI command** (`infamous separate`).
- **Streaming separation** for sources longer than the cap.
- **Separating the master bus, a region, or the live mix.** The source is always one existing stem's audio file.
- **A separation record file** next to the outputs. The stems are ordinary stems; the job log carries the
  model id, the weights' sha256 and the helper version.
- **Cloud separation.** The `StemSeparator` port leaves room for a hosted adapter, which is not built.
- **Fixing the undo file leak** (section 3). It is pre-existing and shared with undone imports.

## Decisions

| # | Decision | Rationale |
|---|---|---|
| S1 | **Scope is separation only**: four stems, `htdemucs`, no removal, no extra models, no CLI, no version management | Chosen by the user; keeps the sub-project near sub-project 5's size and isolates the risky parts (GPU, model provenance) |
| S2 | **The ML code runs in a bundled helper subprocess**, not in-process and not a downloaded executable | Chosen by the user. Crash isolation for GPU drivers, a slim main binary, and the helper is *code we ship* (versioned with the app), so no download/signing/update machinery is needed. The process-group spawn/kill (~15 lines) is **duplicated** from `process_scanner.rs` rather than exported from the plugin adapter, so the plugin adapter stays untouched. Deviates from the overview's in-process `adapters/separation → demucs-rs` sketch; recorded here deliberately |
| S3 | **Weights are converted by us from the official checkpoint and hosted as our release asset**, sha256-pinned, downloaded only after consent | Chosen by the user. Full provenance; nothing third-party at runtime. demucs-rs's default path downloads from a third-party Hugging Face mirror with no checksum and is **not** used |
| S4 | **`demucs-core` is a commit-pinned git dependency**; fork to `Hai-Fai-Solutions/demucs-rs` if we need a patch; vendoring is the last resort | Matches the Vizia pattern; `deny.toml` gains one `allow-git` entry. Pinning makes upstream churn harmless |
| S5 | **A 10-minute source cap**, checked by the command when the prepared frame count is known and again by the helper before decoding/GPU work | The library accumulates all stems in RAM (≈1.8 GB peak at 10 min). Checking twice means no spawn for an obviously long file, and a stale helper cannot exceed the cap |
| S6 | **Entry point: a stem already in the project**, via a new per-strip popup; the source stem stays | Chosen by the user. One code path, no file dialog, composes with import. A "Separate file…" wrapper is a later ~10-line addition |
| S7 | **The four results are ordinary stems**, imported through the existing `StemImporter::import` | Naming, hashing, decoding, resampling, caching and peaks come for free; the stems are indistinguishable from imported ones |
| S8 | **One job covers download, separation and import**; the command carries a consent flag | One progress bar, one cancel button, no second job kind. `allow_model_download: false` enforces "no download without a click"; the flag is a port parameter, not a UI-only promise |
| S9 | **The helper builds wgpu-only in release** (`cpu` feature for CI/smoke) | Keeps the helper small; a runtime CPU fallback is a follow-up. No GPU adapter gives a clear, coded error naming Vulkan/Metal |
| S10 | **No separation record, no model settings page, no version management in v1** | YAGNI for a first cut; the job log carries the model id, the weights' sha256 and the helper version |
| S11 | **One separation at a time, refused at command time**; the adapter's try-lock is the second line of defence | A job queued behind a lock cannot observe its `CancelToken`, and two jobs racing on the weights file would corrupt each other's download. The session already knows the in-flight jobs and their `JobKind` |

## 1. Pieces

One row per file; every seam the plan must touch is named.

| File | Change |
|---|---|
| `crates/application/src/separation_ports.rs` | **new**: `StemSeparator`, `SeparationModels`, `SeparationRequest`, `SeparatedStem`, `StemKind` (+`parse`), `ModelRef`, `ModelInfo`, `ModelStatus`, `SeparationError`, `HELPER_PROTOCOL`, `MAX_SEPARATION_SECONDS` |
| `crates/application/src/session/separation.rs` | **new**: `handle_separation` (the command), the job closure, `apply_separation` |
| `crates/application/src/session/mod.rs` | fields `separator`, `models`, `next_separation`; builder `with_separation(...)`; the dispatch arm |
| `crates/application/src/session/lifecycle.rs` | stale `<project>/cache/separation/*` cleanup in `open_project`, **read-write opens only**, after `install`, best-effort |
| `crates/application/src/session/import.rs` | the `finish` arm for `JobOutput::StemsSeparated`; **three** `JobEvent` matches gain `Status`: the id extraction (~243), the event mapping (~248), and the `import_files` retention check (~272, `matches!(event, JobEvent::Progress { .. })`) |
| `crates/application/src/command.rs` | `Command::SeparateStem { stem, allow_model_download }` and its `kind()` arm |
| `crates/application/src/error.rs` | `AppError::Separation(SeparationError)`; `SeparationError` is `Eq`, so its seconds are `u64`, not `f64` |
| `crates/application/src/job_ports.rs` | `JobKind::SEPARATE`; `JobOutput::StemsSeparated { source, stems: Vec<SeparatedImport> }`; `struct SeparatedImport { kind, imported }`; `JobEvent::Status { id, text }`; `JobContext::status()` and its third callback; `StemImporter::discard` |
| `crates/application/src/event.rs` | `Event::JobStatus { id, text }` |
| `crates/application/src/fakes.rs` | `FakeJobRunner` stores job events in `Arc<Mutex<Vec<_>>>` (the status closure must be `Send + Sync`; `Rc<RefCell<_>>` is not); `FakeStemSeparator`, `FakeSeparationModels`, `FakeStemImporter::discard` |
| `crates/application/src/lib.rs` | re-exports |
| `crates/adapters/jobs/src/runner.rs` | `JobContext::new(cancel, progress, status)`; the status event on the channel; the tests' `terminal()` helper must stop counting `Status` as terminal |
| `crates/adapters/separation` (package `infamous-adapter-separation`) | **new** crate (`default-members`): `SubprocessSeparator`, `HttpModelStore`, `models.rs` constants; the process-group spawn/kill copied from `process_scanner.rs` |
| `crates/adapters/plugins` | **unchanged** |
| `crates/adapters/audio-files/src/importer.rs` | `StemImporter::discard` implementation |
| `apps/separate` (package `infamous-separate`) | **new** workspace member (**not** in `default-members`): binary `infamous-separate`, symphonia decode/probe, `demucs-core`, WAVs, JSON protocol; depends on `infamous-application` for `HELPER_PROTOCOL` |
| `apps/desktop/src/paths.rs` | `XdgDirs` gains `cache`; `Paths` gains `cache_dir`, `models_dir()`, `separate_helper: Option<PathBuf>` (an override; `None` = resolve it), set by `for_os`, `under`, `sandboxed`; `none()` sets `None` |
| `apps/desktop/src/lib.rs`, `options.rs` | read `XDG_CACHE_HOME`/`INFAMOUS_SEPARATE_HELPER`; carry the override into `Options` and the sandbox root |
| `apps/desktop/src/bootstrap.rs` | resolve the helper next to the existing `scan_helper` (`EXE_SUFFIX`, `<profile>/deps` fallback; an override must be absolute); build `HttpModelStore` + `SubprocessSeparator`; put them in `Parts`; `.with_separation(...)` in `assemble`; `Runtime` gains `pub models: Arc<dyn SeparationModels>` and `pub separator: Arc<dyn StemSeparator>` |
| `apps/desktop/src/model/mod.rs` | `JobView.status: Option<String>`; the `Event::JobStatus` arm in `AppModel::apply` (set on status, cleared on the three terminal job events); `AppModel.separation: Option<SeparationView>` (see §6 for the `None` state; the view derives `Debug, Clone, PartialEq` so `Signals` can hold it); `StemView.has_audio` at the production literal (`:506`) |
| `apps/desktop/src/model/project.rs` | `StemView.has_audio`; `StripKey.has_audio`; the production literal (`model/mod.rs:400`) and the three test literals (`ui/mixer.rs:372`, `ui/region_strip.rs:204`, `:210`) |
| `apps/desktop/src/pump.rs` | seed `separation` in `Pump::new`; refresh it after any terminal event of a `SEPARATE` job |
| `apps/desktop/src/flows.rs` | `separate_command(&AppModel, StemId) -> SeparationChoice::{Send(Command), Consent}` |
| `apps/desktop/src/shortcuts.rs` | `UiAction::SeparateStem(StemId)`, `ConfirmSeparation`, `CancelSeparation` |
| `apps/desktop/src/ui/state.rs` | `Signals` gains `separation: Signal<Option<SeparationView>>` (refreshed with the model, so the panel renders `size`/`url`/`licence`/`models_dir` without touching the model on the draw path); `Ui` gains `set_separation_pending(Option<StemId>)` beside `select_stem`/`select_region`, because `with_model` is read-only |
| `apps/desktop/src/ui/mod.rs` | `Screen::SeparationConsent`; the three `UiAction` arms; `refresh` (~442) renders `"{label} — {status}"` when `JobView.status` is set, else the existing `"{label} {fraction} %"` |
| `apps/desktop/src/ui/separation_consent.rs` | **new** panel (cf. `ui/region_export.rs`); `apps/desktop/src/dialogs.rs` stays the OS file-dialog port and is untouched |
| `apps/desktop/src/ui/mixer.rs` | the new `⋯` popup on each strip |
| `domain` | **unchanged** — `Project::add_stem` and `StemSource` already express the result |
| workspace / docs | `demucs-core` (pinned git), `ureq` (rustls), `symphonia`/`hound`/`serde_json` in `apps/separate`; `deny.toml` `allow-git`; `xtask`/CI packaging; overview crate tree; `THIRD_PARTY.md` (weights licence) |

## 2. Ports and types (application, no I/O)

```rust
/// The helper's protocol version. The binary, the adapter and the tests share it.
pub const HELPER_PROTOCOL: u32 = 1;

/// The source cap, in seconds. The command's refusal and the helper's default `--max-seconds`
/// both come from here (the helper takes it as a flag, so a stale helper cannot exceed it).
pub const MAX_SEPARATION_SECONDS: f64 = 600.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StemKind { Drums, Bass, Vocals, Other }   // as_str(), parse(&str) -> Option<StemKind>

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRef { pub id: String }             // "htdemucs"

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {                             // what the consent modal shows
    pub model: ModelRef,
    pub url: String,
    pub size: u64,
    pub licence: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelStatus { Missing, Ready }            // existence only; hashing happens in `ensure`

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparationRequest {
    pub source: PathBuf,      // already resolved through `resolve_audio`
    pub out_dir: PathBuf,     // a directory the job created exclusively for this run
    pub weights: PathBuf,     // verified safetensors
    pub model: ModelRef,
    pub max_seconds: f64,     // the cap (S5); the helper enforces it as well
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparatedStem { pub kind: StemKind, pub path: PathBuf }

pub trait StemSeparator: Send + Sync {
    /// Blocks the job thread. `progress` is 0…1 within the separation; `status` is the human
    /// line for a long phase ("Preparing GPU (first run)").
    fn separate(&self, request: &SeparationRequest, cancel: &CancelToken,
                progress: &mut dyn FnMut(f32), status: &mut dyn FnMut(&str))
        -> Result<Vec<SeparatedStem>, SeparationError>;
}

pub trait SeparationModels: Send + Sync {
    fn info(&self) -> ModelInfo;
    fn status(&self) -> ModelStatus;          // existence only — cheap for the UI thread
    fn consent_given(&self) -> bool;          // the models/<id>.consent marker
    /// `false`: verify an existing file only. A mismatch **quarantines** the file (renames it to
    /// `<file>.bad`) so the next status is `Missing`, then returns `ChecksumMismatch`.
    /// `true`: download or repair, then verify. The first successful download records consent.
    fn ensure(&self, allow_download: bool, cancel: &CancelToken,
              progress: &mut dyn FnMut(f32), status: &mut dyn FnMut(&str))
        -> Result<PathBuf, SeparationError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeparationError {
    ModelMissing,
    Download { message: String },
    ChecksumMismatch,
    Busy,
    HelperMissing,
    HelperOutdated { found: u32, expected: u32 },      // protocol versions
    SourceTooLong { limit_s: u64, actual_s: u64 },     // seconds: `AppError` is `Eq`
    NoGpu { message: String },
    BadSource { message: String },                     // unreadable, empty, >2 channels, decode failure
    HelperCrashed { exit: Option<i32>, signal: Option<i32>, stderr: String },
    HelperFailed { message: String },                  // the helper's own `internal` error
    HelperUnresponsive,
    Protocol { message: String },
    Cancelled,                                         // a port stopped because the job was cancelled
}
```

`JobContext` gains a status callback, so any job can emit text:

```rust
impl JobContext {
    pub fn report(&self, fraction: f32);   // -> JobEvent::Progress
    pub fn status(&self, text: &str);      // -> JobEvent::Status -> Event::JobStatus
}
```

**Who formats what.** `SeparationError::Display` renders the section 7 sentence, substituting `<reason>`/
`<message>` where the row has one; nothing else becomes user-facing text. `HelperCrashed` and `HelperFailed`
are separate variants so each row has exactly one sentence. Progress *status* strings are formatted by the
component that knows them — the store: "Verifying model", "Downloading model N %"; the adapter: "Preparing
GPU (first run)" from the helper's `warmup` phase — and only travel through the `status` callback, never
through an error. Raw detail (exit codes, helper stderr, the hash found) goes to the log.

`StemKind` lives in `application`, not `domain`: the project never stores a separation vocabulary, only
ordinary stems.

**Kind mapping has exactly one owner: the helper.** It emits `StemId::as_str()` values from `demucs-core`
(`drums`, `bass`, `other`, `vocals`); the adapter parses them with `StemKind::parse` and an unknown string is
`Protocol`. `StemKind`'s declaration order (drums, bass, vocals, other) is only the display/import order.

## 3. Command, job and the session flow

```rust
Command::SeparateStem { stem: StemId, allow_model_download: bool }
JobKind::SEPARATE = JobKind("separate-stem")
JobOutput::StemsSeparated { source: StemId, stems: Vec<SeparatedImport> }   // in job_ports.rs
```

**Refusals**, all before any job exists:

| Situation | Error |
|---|---|
| No project open | `AppError::NoProject` |
| The project is read-only | `AppError::ReadOnly` (as `save_project` returns) |
| The project has no folder on disk (anonymous) | `AppError::Storage` — the repository's `cache_dir()`/`resolve_audio` fail; this check runs before `resolve_audio` |
| Unknown stem, or a stem without `audio_file` | `AppError::Port { .. }` |
| No separator configured | `AppError::Port { .. }` |
| A `SEPARATE` job is already in flight | `AppError::Separation(Busy)` (S11) |
| Prepared frame count known and over the cap | `AppError::Separation(SourceTooLong { .. })` |

The in-flight check reads the session's own `in_flight` map: every entry carries its `JobKind`, so this is a
scan, not new bookkeeping. It runs *before* the job is submitted, which is why two clicks on **Download**
cannot start two downloads.

The command does **not** check the model. `allow_model_download` is the consent: with `false`, a missing
model is `ModelMissing`, a corrupt cached file is quarantined and `ChecksumMismatch`; with `true`, the job
repairs.

The command resolves, on the main thread, everything the closure needs — `source` through
`self.repository.resolve_audio(&stem.source.audio_file)` (**not** a join: `audio_file` is already
project-relative, `audio/kick.wav`; `resolve_audio` also refuses a path that escapes `audio/`, and its
`StorageError` becomes `AppError::Storage` via the existing `#[from]`), plus `audio_dir`, `cache_dir`, `rate`,
the source file's name stem and the temp-dir path — then submits with `start()` (never
`start_for(…, Some(source), …)`: a failure must not mark the untouched source `StemUnavailable`).

`out_dir = cache_dir / "separation" / format!("{}-{}-{}", pid, epoch, n)`: `pid` the process id, `epoch` the
session's project epoch (the same counter the job results are checked against), `n` = `next_separation`,
incremented per command. The job creates the parent with `create_dir_all` (the folder may not exist yet) and
then `out_dir` with `create_dir` (**not** `create_dir_all`): an existing path is an error, so a name
collision can never mix files.

`open_project` removes stale `<project>/cache/separation/*` for **read-write** opens only, after `install`,
best-effort (a failure is logged, never fails the open). A directory that a still-returning job is writing
into makes `remove_dir_all` fail harmlessly — the job deletes its own `out_dir` on every outcome.

The job, in order:

1. Create the parent, then `out_dir`; fail → job fails. Status: "Preparing".
2. `ensure(allow_model_download, …)` — **0–15 %**, `job = fraction * 15`. Status: "Verifying model" /
   "Downloading model N %".
3. `separate()` — **15–85 %**, `job = 15 + fraction * 70`. A second concurrent run returns `Busy`
   immediately (second line of defence; normally the command refused it). `phase: warmup` becomes status
   "Preparing GPU (first run)".
4. Validate the result **before importing anything**: exactly one stem per `StemKind`, and each reported path
   must be **exactly** `out_dir/<kind>.wav` (same parent, that file name); anything else is `Protocol` and the
   job fails with nothing imported.
5. For each stem in `StemKind` order: rename `out_dir/<kind>.wav` to `out_dir/<source file stem> - <kind>.wav`,
   then `StemImporter::import()` — the importer's own 0…1 callback is mapped into its slice,
   `job = 85 + (i + fraction) * 5`, so the four slices are 85–90, 90–95, 95–100 (and a cancelled import holds
   the bar where it stopped). The importer derives the stem's
   display name from the file name, so the project gains `mix - drums`, `mix - bass`, `mix - vocals`,
   `mix - other`. The **`audio/` file** name is what the importer de-duplicates with `-2`, `-3`;
   separating the same mix twice therefore yields two stems both *displayed* `mix - drums` (the second one's
   file is `mix - drums-2.wav`). The source file name is already sanitised by the importer that created it;
   the stem's **display** name is never used, so `a/b` or `..` cannot reach a path.
6. Delete `out_dir` — always, on success, failure and cancel.
7. Return `JobOutput::StemsSeparated { source, stems }`.

**Atomicity.** If step 5 fails part-way, the job calls `StemImporter::discard(file_name, audio_dir)` for every
stem it already imported and returns the failure; no `JobOutput` is produced, so the session adds nothing.
Cache entries written for discarded stems are left to the cache, which is disposable by design.

**`StemImporter::discard`** mirrors `MixExporter::discard`: `fn discard(&self, file_name: &str, audio_dir: &Path)`.
`file_name` is a **bare file name** (the job takes `Path::new(imported.audio_file).file_name()`), never a
project-relative path; the implementation refuses a name containing a separator or `..`, joins it to
`audio_dir`, removes it, and logs a failure instead of returning one.

**Applying the result.** The `finish` arm calls `apply_separation` — `pub(super)`, because `finish` lives in
the sibling `session::import` module — which requires exactly one stem per kind
(a defensive duplicate of step 4); if that ever fires it discards all four through `self.importer` (with
`repository.audio_dir()`) and returns `Ok(vec![Event::JobFailed { .. }])`. On success it adds all four to a
clone, then `apply_project` + `commit_edit(snapshot, events)`: **one** undo step. `Project::add_stem` can
still fail (`TooManyStems`, 64 stems): then the four files are discarded and the arm returns the same
`Event::JobFailed`. On success the event order is `JobFinished`, four `StemAdded`, one `ProjectChanged`,
`HistoryChanged` (appended by `commit_edit`), and four `request_peaks` calls. The epoch check drops a result
that arrives after the project was closed or replaced.

**Undo, and the file leak we accept.** Undo removes all four stems from the project in one step, but the
existing `removed_audio` machinery only covers `remove_stem`, so the four `audio/` files are **not** deleted
when a separation is undone — the same pre-existing leak as undoing an import (≈0.85–1.8 GB at the cap).
This sub-project does not fix it; it is named here so the plan does not claim otherwise.

## 4. The helper

`apps/separate`, package `infamous-separate`, binary `infamous-separate`.

```
infamous-separate --input <file> --out <dir> --weights <file> --model htdemucs --max-seconds 600
infamous-separate --version        # {"version":"0.1.0","protocol":1}
```

stdout carries protocol only, one JSON object per line; logs go to stderr (captured by the adapter and written
to our log files):

```jsonc
{"version":"0.1.0","protocol":1}                                     // --version, no weights read
{"event":"phase","phase":"warmup"}                                   // first run: shader/autotune warmup
{"event":"progress","fraction":0.42}                                 // 0…1 over the chunks
{"event":"done","stems":[{"kind":"drums","path":"<out>/drums.wav"}, …]}
{"event":"error","code":"source-too-long","message":"…","limit":600,"actual":872}
```

**Stream rules** (the adapter enforces them; every breach is `Protocol` unless stated):

| Case | Rule |
|---|---|
| A line that is not a JSON object, or longer than 64 KiB | error |
| Total stdout over 1 MiB | error (the reader stops, the group is killed) |
| `error` line | authoritative **whatever the exit code**; exit 0 alongside it is logged as a helper bug |
| Non-zero exit with no `error` line | `HelperCrashed { exit, signal, stderr tail }` |
| Exit 0 with neither `done` nor `error` | error |
| Lines after `done` | logged and ignored; `done` ends the stream |
| Unknown `event` or `phase` | ignored (forward-compatible) |
| `fraction` outside 0…1 | clamped |
| stderr | drained continuously into the log, 1 MiB cap then dropped — an undrained pipe would deadlock a chatty helper |

**Error codes → `SeparationError`** (an unknown code is `Protocol`):

| code | variant |
|---|---|
| `source-too-long` (`limit`, `actual`) | `SourceTooLong { limit_s, actual_s }` |
| `no-gpu` | `NoGpu` |
| `bad-input`, `decode` | `BadSource` |
| `internal` | `HelperFailed { message }` |

Version handshake: the adapter runs `--version` once, on the first `separate()`, and compares `protocol` with
`HELPER_PROTOCOL`; a mismatch is `HelperOutdated { found, expected }`, a missing or unreadable binary is
`HelperMissing`. The version is logged.

Inside, the helper:

1. Probes the source with symphonia: format readable, **1 or 2 channels** (mono is duplicated; more is
   `bad-input`), duration ≤ `--max-seconds` — refused **before decoding the whole file**.
2. Decodes to two `Vec<f32>` at the source's native rate and re-checks the decoded length against the cap.
3. Loads the weights with `Demucs::from_bytes(ModelOptions::FourStem, bytes, device)`; emits `phase: warmup`
   before `warmup()` when the autotune cache is empty.
4. Runs `separate_with_listener`; the listener emits `progress` from `ChunkStarted/ChunkDone` and maps each
   stem with `StemId::as_str()`. `demucs-core` resamples to its 44.1 kHz internally and back to the **input**
   rate, so the helper does no resampling of its own (Task 0 confirms this). Cancel is the parent killing the
   process group.
5. Writes one stereo WAV per stem (f32, **source rate**) as `<out>/<kind>.wav` — **the job** gives the files
   their user-facing names — then emits `done`.

The helper does not read settings, does not know the project, and never downloads anything.

## 5. Weights: provenance, consent, verification

- **Conversion (once, by us):** run `demucs-rs`'s `bench/dump_checkpoints.py` against the official
  `facebookresearch/demucs` `htdemucs` checkpoint, producing `htdemucs.safetensors`.
- **Licence gate — hard:** Task 0 confirms that the checkpoint may be redistributed. If it may not, the
  sub-project **stops** and comes back for a decision. There is no "point at the official URL" fallback: the
  official artifact is a `.th` checkpoint and the helper loads safetensors, so that fallback cannot work.
- **Hosting:** the file is a release asset of this repository, with its sha256 and size recorded.
- **Constants:** `crates/adapters/separation/src/models.rs` holds `MODEL_ID`, `URL`, `SHA256`, `SIZE`,
  `LICENCE`; `HELPER_PROTOCOL` lives in `separation_ports.rs`. The job log records `MODEL_ID` and `SHA256`.
- **Store:** `HttpModelStore::new(models_dir)`. `status()` is a file existence check. `ensure()`:
  - `allow_download: false` — hash the cached file (84 MB, a fraction of a second); missing → `ModelMissing`,
    match → the path, mismatch → **rename the file to `<file>.bad`** (so the next `status()` is `Missing` and
    the consent screen can appear) and return `ChecksumMismatch`.
  - `allow_download: true` — the same, but a missing or mismatched file is downloaded to
    `<file>.<pid>.part` through `ureq` (rustls), capped at `SIZE + 1 MiB`, with a 30-minute transfer deadline,
    hashed while writing, and renamed atomically only after the hash matches. The per-process part name means
    two app instances cannot delete each other's partial file; the atomic rename makes the last verified
    writer win. Every failure and cancel deletes its own part file.
  - The first successful download writes the consent marker `<models>/<id>.consent`; `consent_given()` is its
    existence. `ensure(true)` on a repair re-uses the marker.
- **Cache dir:** `apps/desktop/src/paths.rs` gains a cache root that follows the module's existing policy —
  macOS `~/Library/Caches/infamous-audio`, otherwise `XDG_CACHE_HOME/infamous-audio` or
  `~/.cache/infamous-audio`; `Paths::under` (tests) and `Paths::sandboxed` (`--data-dir`) put `models/` inside
  their own root, so a test run never writes into the user's home. `models_dir()` → `<cache>/models/`.
- **Consent:** section 6. A first-use download requires the click; a repair is covered by the marker the first
  consent left behind.

## 6. UI

- **Entry point (new UI, not an existing menu):** each mixer strip gains a small `⋯` button that opens a
  popup, built on Vizia's `PopupEvent` like the toolbar's `Dropdown`. Its one item is **"Separate into
  stems…"**, disabled when the stem has no audio. `M ▾` keeps its current behaviour (select the stem and open
  the Rack tab); it does not become a menu. `StripKey.has_audio` (from `StemView.has_audio`, itself from
  `stem.source.audio_file.is_some()`) — not `ready`: a file that is not yet decoded is still separable.
- **The decision** is `flows::separate_command(&AppModel, StemId)`:
  - `separation` is `None` (no pump yet), or `status == Missing && !consent` → `SeparationChoice::Consent`;
  - otherwise → `Send(Command::SeparateStem { stem, allow_model_download: consent })`. With consent, a repair
    is allowed; without it, a `Ready` model is verified but never re-downloaded.
- **State:** `AppModel.separation: Option<SeparationView>` where `SeparationView { info, status, consent,
  models_dir, pending: Option<StemId> }`. It is `None` until `Pump::new` seeds it from `models.info()`,
  `status()`, `consent_given()` and `Runtime.paths.models_dir()`, and is refreshed after **every** terminal
  event of a `SEPARATE` job (finished, failed and cancelled alike — a failure is exactly when the status may
  have changed). `None` is treated as *missing and unconsented* — the conservative choice, so a model built
  without a pump (a headless test) can never trigger a download; `ModelInfo` therefore needs no `Default`.
- **Consent screen:** `Screen::SeparationConsent` + `ui/separation_consent.rs`. Choosing Consent sets
  `separation.pending = Some(stem)` and shows the screen; the panel states what (HTDemucs v4 weights), how
  big (`info.size`), from where (`info.url`), under which licence (`info.licence`), and where it is stored
  (`separation.models_dir`). **Download** (`UiAction::ConfirmSeparation`) takes `pending`, sends
  `Command::SeparateStem { stem, allow_model_download: true }`, clears `pending` and closes the screen;
  **Cancel** (`UiAction::CancelSeparation`) clears `pending` and closes it.
- **Progress, status and cancel:** the job appears wherever jobs already appear, labelled `Separate <stem>`;
  `JobView.status` shows "Downloading model 34 %", "Verifying model", "Preparing GPU (first run)" as
  `"{label} — {status}"` (the store's percentage is its own, not the job's 0–15 %). Once a status has arrived
  the phase text replaces the percentage for the rest of the job — intended, because the phase says more than
  a stalled-looking bar — and a later `Progress` does not clear it. Cancel uses the existing
  `Command::CancelJob`.
- **Result:** four new strips, four lanes, four waveforms (peaks arrive as for any stem). The source stem is
  untouched.
- **Failures:** the existing job-failure surface, with the messages of section 7. A quarantined model makes
  the next click offer the consent screen again — the repair path always exists.

## 7. Errors

Every row leaves the project exactly as it was.

| Situation | Behaviour | User-facing message |
|---|---|---|
| Weights missing, consent declined | No command is sent | — (screen closes) |
| Weights missing, `allow_model_download: false` | Job fails before spawning | "The separation model is not installed" |
| Download fails / offline | Part file deleted | "Could not download the separation model: <reason>" |
| Checksum mismatch, no consent | The file is quarantined to `<file>.bad`; the next click consents | "The separation model did not match its checksum" |
| Checksum mismatch, consent given | Re-downloaded transparently | — |
| Another separation is running | The command is refused before a job exists | "Another separation is already running" |
| Read-only project | The command is refused | "This project is read-only" |
| Source longer than the cap | Refused by the command, else by the helper | "This mix is `<m:ss>`; separation is limited to `<m:ss>`" |
| Stem has no audio file | Refused (the popup is disabled; the command checks too) | "This stem has no audio file" |
| No usable GPU adapter | Helper exits `no-gpu` | "Separation needs a GPU with Vulkan or Metal" |
| Helper binary missing | Reported on the first `separate()`, i.e. at step 3 — after a possible model download; deliberate, since probing earlier would need a second probe | "The separation helper is missing from this installation" |
| Helper protocol mismatch | Reported on the first `separate()` | "The separation helper is out of date; reinstall the app" |
| Unreadable / empty / >2-channel / undecodable source | `bad-input` or `decode` | "This file cannot be separated: <reason>" |
| Helper crashes (`SIGSEGV`, OOM-kill) | No `error` line; group killed | "The separation helper stopped unexpectedly (signal N)" / "(exit N)" |
| Helper reports `internal` | `HelperFailed` | "The separation helper failed: <message>" |
| Helper hangs | No `progress` for 5 min (15 min after `warmup`) → kill group | "Separation stopped responding" |
| Garbage on stdout / oversized line / wrong path | `Protocol`; stdout capped at 1 MiB | "The separation helper sent an unexpected reply" |
| Cancel | Process group killed, temp dir deleted | Job cancelled |
| One of four imports fails, or the project is full | Imported `audio/` files discarded; `JobFailed`; nothing added | The import's reason, or `ProjectError::TooManyStems`'s own `Display` |
| Project closed mid-job | Epoch check drops the result (as for imports) | — |

## 8. Limits and numbers

- **600 s** source cap (`MAX_SEPARATION_SECONDS` in `separation_ports.rs`; the helper takes it as
  `--max-seconds`), checked by the command (prepared frame count, when known) and by the helper (probed
  duration, then decoded length).
- **≈1.8 GB** peak helper RAM at the cap. Temp disk for the four WAVs at the **source rate** is **≈0.85 GB at
  44.1 kHz** and **≈1.8 GB at 96 kHz**, under `<project>/cache/separation/`, removed on every outcome.
- **1 MiB** stdout cap, **64 KiB** per line, **1 MiB** stderr log cap. **Watchdog:** no `progress` line for 5
  minutes → kill; after a `warmup` phase line, 15 minutes, because first-run autotune on a slow GPU is the one
  plausible long silence.
- **One separation at a time**; a second command is refused with `Busy` (S11).
- **84 MB** weights, one file, no resume; **30 min** download deadline; **+1 MiB** size guard.
- Progress: download/verify 0–15 %, separation 15–85 %, imports 85/90/95/100 %.
- Temp audio lives under `<project>/cache/separation/<pid>-<epoch>-<n>/`, created exclusively and removed on
  every outcome; stale directories are deleted when a project is opened read-write.

## 9. Testing

| Layer | How |
|---|---|
| `application` | Fake `StemSeparator` + fake model store. Four stems in **one** undo step; undo removes the four stems; cancel and failure leave the project identical; no project / read-only / anonymous / unknown stem / no audio / no separator / over-cap refused; a second `SEPARATE` while one is in flight refused with `Busy` **before** `ensure`; `ModelMissing` without consent, download with it; `ChecksumMismatch` without consent **quarantines** the file so the next `status()` is `Missing`; `Busy` from the adapter surfaces too; a result missing or repeating a kind, or with a wrong path, refused with **nothing imported**; `add_stem` failing at 64 stems discards all four and emits `JobFailed`; `JobEvent::Status` becomes `Event::JobStatus`, is retained as a non-terminal event by the import path, and is dropped for an unknown or old-epoch job; a failed separation never emits `StemUnavailable` for the source |
| `adapters/separation` | **Fake helper shell scripts**, as the plugin-scanner tests do: happy path, every error code, crash (`kill -SEGV $$`), hang (watchdog), stdout flood (both caps), cancel kills the group **and a forked descendant**, cancel before spawn, `Busy` while another run holds the slot, `--version` protocol mismatch, unknown `event`, out-of-range fraction, stderr flood. Model store: local HTTP server, sha256 mismatch quarantines, corrupt-but-right-sized cache, atomic rename, per-pid part file, transfer deadline, cancel deletes the part file, consent marker written once |
| `adapters/audio-files` + job path | `discard` removes a bare file inside `audio/`, refuses `../`, a separator and an absolute path, logs instead of failing; a failed import discards the stems already landed |
| `apps/separate` | Arg parsing, duration probe and cap refusal, mono duplication and >2-channel refusal, protocol emission, exit codes, `--version`, and a unit test pinning the four kind strings — all without weights, on generated WAVs |
| Opt-in smoke test | `#[ignore]`, `INFAMOUS_SEPARATION_WEIGHTS` env var, `cpu` feature: real weights on a synthetic mix; four stems, stem sum ≈ source, native-rate round trip, cap enforced. Never in CI |
| `apps/desktop` | Headless model tests: the popup item is present and disabled without audio; `separate_command` offers consent only when the model is missing and unconsented, and passes the consent flag otherwise; the consent screen renders size/URL/licence/models dir and carries the pending stem; confirming sends the command for **that** stem; four strips after a fake separation; undo empties them; `JobView.status` is set by `Event::JobStatus`, cleared on the three terminal events, and rendered by `refresh`. The final headless walk covers import → separate (fake helper) → four lanes → undo |

`apps/separate` is tested with `cargo test -p infamous-separate --features cpu`, run by a CI job that also
builds the release helper. No golden files for model output: there is no deterministic target, and
`demucs-core` already owns stem-sum validation (`tests/stem_sum.rs`).

## 10. Risks

1. **Weights redistribution terms** — the hard gate in section 5. If they forbid it, the sub-project stops for a
   decision rather than shipping a fallback that cannot work.
2. **`demucs-core` is 0.1.0 and must be verified end to end** — Task 0 runs it on a real file and records wall
   time, peak RAM, the native-rate round trip and whether wgpu initialises. Pinned commit; fork-to-our-org is
   the agreed escape hatch; vendoring last.
3. **Burn + wgpu build weight** — minutes of compile time and tens of MB in the helper; confined to
   `apps/separate`, which is out of `default-members`, so the normal build and test loop is unaffected.
4. **No GPU on some Linux setups** (VMs, old drivers, remote desktops) — the feature is unavailable there in
   v1, with a clear error; the `cpu` fallback is a follow-up.
5. **≈1.8 GB RAM and ≈0.85 GB temp disk at the cap** on small machines — documented; lowering the cap is one
   constant.
6. **First run is slow** (shader warmup/autotune) — surfaced through `JobStatus`, never silent.
7. **Undone separations leave their audio files** (the pre-existing import leak) — accepted and documented;
   fixing it belongs with the undo file-tracking work, not here.
8. **Merge conflicts with 6a/6b** in `application/{command,event,job_ports,lib}.rs` and desktop wiring — the two
   new crates are conflict-free; the shared edits are kept minimal and land last.

## 11. Sequencing (input for the plan)

1. **Task 0 — gate and spike:** verify the repo and toolchain; convert the weights; confirm the licence (hard
   gate); build the helper against `demucs-core`; run a 30 s file through it on the development machine and
   record wall time, peak RAM, the native-rate round trip and whether wgpu initialises.
2. Ports, types, events, `JobContext::status`, `StemImporter::discard` and the fakes (application + jobs).
3. Model store adapter (info, status, consent marker, hashing, quarantine, download, atomic cache).
4. Subprocess adapter (protocol, process group, watchdog, cancel, `Busy`, path containment) — fake helpers.
5. Helper skeleton (args, probe, cap, protocol) with the `cpu` feature.
6. Helper inference (demucs-core, warmup, progress, WAVs).
7. Session: command, refusals, job, atomic import, one undo step, stale-temp cleanup.
8. Desktop: cache dir, helper resolution, wiring, model view, consent screen, strip popup, `JobStatus` rendering.
9. Headless walk, user guide, architecture/THIRD_PARTY updates, and the sub-project 8 review.
