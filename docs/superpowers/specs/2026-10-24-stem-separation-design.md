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
- **Progress and cancel** through the existing `JobRunner`/`CancelToken`/`JobContext` ports, plus **one
  general status-text event** so a long warmup or download is never a frozen bar (section 3).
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
- **A separation record file** next to the outputs. The stems are ordinary stems; the job log records the
  model id, the weights' sha256 and the helper version.
- **Cloud separation.** The `StemSeparator` port leaves room for a hosted adapter, which is not built.

## Decisions

| # | Decision | Rationale |
|---|---|---|
| S1 | **Scope is separation only**: four stems, `htdemucs`, no removal, no extra models, no CLI, no version management | Chosen by the user; keeps the sub-project near sub-project 5's size and isolates the risky parts (GPU, model provenance) |
| S2 | **The ML code runs in a bundled helper subprocess**, not in-process and not a downloaded executable | Chosen by the user. Crash isolation for GPU drivers, a slim main binary, and the helper is *code we ship* (versioned with the app), so no download/signing/update machinery is needed. Reuses the plugin scanner's process-group kill (`crates/adapters/plugins/src/process_scanner.rs`). Deviates from the overview's in-process `adapters/separation → demucs-rs` sketch; recorded here deliberately |
| S3 | **Weights are converted by us from the official checkpoint and hosted as our release asset**, sha256-pinned, downloaded only after consent | Chosen by the user. Full provenance; nothing third-party at runtime. demucs-rs's default path downloads from a third-party Hugging Face mirror with no checksum and is **not** used |
| S4 | **`demucs-core` is a commit-pinned git dependency**; fork to `Hai-Fai-Solutions/demucs-rs` if we need a patch; vendoring is the last resort | Matches the Vizia pattern; `deny.toml` gains one `allow-git` entry. Pinning makes upstream churn harmless |
| S5 | **A 10-minute source cap**, checked by the session when the prepared frame count is known and again by the helper before decoding/GPU work | The library accumulates all stems in RAM (≈1.8 GB peak at 10 min). Checking twice means no spawn for an obviously long file, and a stale helper cannot exceed the cap |
| S6 | **Entry point: a stem already in the project**, via a new per-strip popup; the source stem stays | Chosen by the user. One code path, no file dialog, composes with import. A "Separate file…" wrapper is a later ~10-line addition |
| S7 | **The four results are ordinary stems**, imported through the existing `StemImporter::import` | Naming, hashing, decoding, resampling, caching and peaks come for free; the stems are indistinguishable from imported ones |
| S8 | **One job covers download, separation and import** | One progress bar, one cancel button, no second job kind. Download/verify 0–15 %, separation 15–85 %, imports 85–100 % |
| S9 | **The helper builds wgpu-only in release** (`cpu` feature for CI/smoke) | Keeps the helper small; a runtime CPU fallback is a follow-up. No GPU adapter gives a clear, coded error naming Vulkan/Metal |
| S10 | **No separation record, no model settings page, no version management in v1** | YAGNI for a first cut; the job log carries the model id, the weights' sha256 and the helper version |
| S11 | **One separation at a time: a second request fails fast with `Busy`** rather than waiting on a lock | Two helpers would double GPU and RAM use. Failing fast keeps cancellation responsive: a job queued behind a lock cannot observe its `CancelToken` (the overview's "GPU queue" is a later, general feature) |

## 1. Pieces

| Crate / file | New or changed |
|---|---|
| `crates/application/src/separation_ports.rs` | **new**: `StemSeparator`, `SeparationModels`, `SeparationRequest`, `SeparatedStem`, `StemKind`, `ModelRef`, `ModelInfo`, `ModelStatus`, `SeparationError` |
| `crates/application/src/session/separation.rs` | **new**: the command handler, the job closure, `apply_separation` (the atomic result) |
| `crates/application/src/session/mod.rs` | one dispatch arm in `handle` (like `CancelJob`), and the `apply_separation` call from `finish` |
| `crates/application/src/session/import.rs` | one arm in `finish` for `JobOutput::StemsSeparated`, calling `apply_separation` |
| `crates/application/src/command.rs` | `Command::SeparateStem { stem }` and its arm in `kind()` |
| `crates/application/src/job_ports.rs` | `JobKind::SEPARATE`, `JobOutput::StemsSeparated { source, stems: Vec<SeparatedImport> }`, `JobEvent::Status { id, text }`, `StemImporter::discard` |
| `crates/application/src/event.rs` | `Event::JobStatus { id, text }` |
| `crates/application/src/fakes.rs` | `FakeStemSeparator`, `FakeSeparationModels`, `FakeStemImporter::discard` |
| `crates/application/src/lib.rs` | re-exports of the new types |
| `crates/adapters/separation` | **new** crate: `SubprocessSeparator`, `HttpModelStore` (constants, atomic verified download, cached hash check) |
| `crates/adapters/audio-files/src/importer.rs` | `StemImporter::discard` implementation (contained in `audio/`) |
| `apps/separate` | **new** workspace member, binary `infamous-separate`: symphonia decode + duration probe, `demucs-core` inference, WAV writing, JSON protocol. **Excluded from `default-members`** so `cargo test` never compiles Burn |
| `apps/desktop/src/paths.rs` | a **cache directory** (`XDG_CACHE_HOME`, else `~/.cache`) and `models_dir()` — `XdgDirs` currently has only `config` and `state` |
| `apps/desktop/src/main.rs` (composition) | construct the model store with `models_dir()` and the separator with the resolved helper path (like `bundled_plugins`), then `with_separator`/`with_models` |
| `apps/desktop/src/ui/mixer.rs` | a new `⋯` popup on each strip (Vizia `PopupEvent`, patterned on the toolbar's `Dropdown`); `M ▾` keeps its current meaning (open the Rack tab) |
| `apps/desktop/src/dialogs.rs` | the consent modal, following the existing dialog pattern |
| `crates/application/src/session/mod.rs` | `SessionHandler` gains `separator`, `models`, and a `next_separation: u64` counter (the temp-dir name) |
| `domain` | **unchanged** — `Project::add_stem` and `StemSource` already express the result |
| workspace | `demucs-core` (pinned git, `apps/separate` only), `ureq` (rustls) for the store, `symphonia`/`hound`/`serde_json` in `apps/separate`; `deny.toml` `allow-git` entry; `xtask`/CI packaging of the helper |

## 2. Ports and types (application, no I/O)

```rust
/// The four HTDemucs v4 stems, in the order the project lists them.
pub enum StemKind { Drums, Bass, Vocals, Other }   // as_str(): "drums" | "bass" | "vocals" | "other"

pub struct ModelRef { pub id: String }             // "htdemucs"

pub struct ModelInfo {                             // what the consent modal shows
    pub model: ModelRef,
    pub url: String,
    pub size: u64,
    pub licence: String,
}

pub enum ModelStatus { Missing, Ready }            // existence only; hashing happens in `ensure`

pub struct SeparationRequest {
    pub source: PathBuf,      // the stem's file in audio/, any format symphonia reads
    pub out_dir: PathBuf,     // an empty directory the job created for this run
    pub weights: PathBuf,     // verified safetensors
    pub model: ModelRef,
    pub max_seconds: f64,     // the cap (S5); the helper enforces it as well
}

pub struct SeparatedStem { pub kind: StemKind, pub path: PathBuf }

pub enum SeparationError {
    ModelMissing,
    Download { message: String },
    ChecksumMismatch,
    Busy,
    HelperMissing,
    HelperOutdated { found: u32, expected: u32 },
    SourceTooLong { limit: f64, actual: f64 },
    NoGpu { message: String },
    BadSource { message: String },          // unreadable, >2 channels, empty
    HelperFailed { exit: Option<i32>, message: String },
    HelperUnresponsive,
    Protocol { message: String },
    Port(PortError),
}

pub trait StemSeparator: Send + Sync {
    /// Blocks the job thread; cooperative in `cancel`; `progress` is 0…1 within the separation.
    fn separate(&self, request: &SeparationRequest, cancel: &CancelToken,
                progress: &mut dyn FnMut(f32)) -> Result<Vec<SeparatedStem>, SeparationError>;
}

pub trait SeparationModels: Send + Sync {
    /// What the consent modal states (URL, size, licence).
    fn info(&self) -> ModelInfo;
    /// Existence only — cheap enough for the UI thread.
    fn status(&self) -> ModelStatus;
    /// Hashes a cached file (re-downloading on a mismatch) or downloads it; returns its path.
    fn ensure(&self, cancel: &CancelToken,
              progress: &mut dyn FnMut(f32)) -> Result<PathBuf, SeparationError>;
}
```

`StemKind` lives in `application`, not `domain`: the project never stores a separation vocabulary, only
ordinary stems. `SeparationError` renders user-facing messages (section 7) and keeps raw detail for the log.

**Kind order.** `demucs-core` returns stems in the model's source order — **drums, bass, other, vocals**
(`HTDEMUCS.stems`). The adapter maps each source index to `StemKind` by identity, never by position in our
enum; `StemKind`'s declaration order (drums, bass, vocals, other) is only the display/import order.

## 3. Command, job and the session flow

```rust
Command::SeparateStem { stem: StemId }
JobKind::SEPARATE = JobKind("separate-stem")
JobOutput::StemsSeparated { source: StemId, stems: Vec<SeparatedImport> }
struct SeparatedImport { kind: StemKind, imported: ImportedStem }   // the kind survives the boundary
```

`Event::JobStatus { id, text }` (and `JobEvent::Status { id, text }`) is the one new event surface: the job
reports "Downloading model 34 %", "Verifying model", "Preparing GPU (first run)". It is general — other jobs
may use it later — and the existing job rows render it.

The command is refused (`AppError::Port`) when: no project is open, the stem does not exist, the stem has no
`audio_file`, no separator is configured, or the prepared frame count (when known) already exceeds the cap.
It does **not** check the model — that is the desktop's consent step (section 6); the job reports
`ModelMissing` if it is still absent.

The job is submitted with `start()` — **not** `start_for(spec, Some(source), …)`: a failed separation must
never mark the untouched source stem `StemUnavailable`.

The session computes `out_dir = cache_dir / "separation" / format!("{}-{}", epoch, next_separation)` (the
counter is a session field; `JobSpec.run` is built before a `JobId` exists). The job closure creates it.

The job, in order:

1. Create `out_dir` (fail → job fails). Resolve `source` and the stem's display name. Nothing of the open
   project crosses into the thread.
2. `SeparationModels::ensure()` — 0–15 %. A cached file is **hashed on every run** (84 MB, a fraction of a
   second) and re-downloaded on a mismatch; the download streams to `<file>.part`, hashes while writing,
   verifies, then renames. `CancelToken` aborts and deletes the part file. A stale part file from a previous
   run is deleted first (no resume).
3. `StemSeparator::separate()` — 15–85 %. A second concurrent separation returns `Busy` at once (S11).
4. For each `SeparatedStem`, in `StemKind` order: rename its `<kind>.wav` to `<stem name> - <kind>.wav`, then
   `StemImporter::import()` into `audio/` — 85–100 %, a quarter of the span per stem. The importer derives the
   stem name from the file name, so the project gains `mix - drums`, `mix - bass`, `mix - vocals`,
   `mix - other` (with the importer's usual `-2` suffixes on collision).
5. Delete `out_dir` — always, on success, failure and cancel.
6. Return `JobOutput::StemsSeparated { source, stems }`.

**Atomicity.** If step 4 fails part-way, the job calls `StemImporter::discard(request, audio_file)` for every
stem it already imported and returns the failure; no `JobOutput` is produced, so the session adds nothing.
`discard` mirrors `MixExporter::discard`: it removes the file, logs a failure instead of returning one, and
refuses a path outside the `audio_dir` it is given. Cache entries written for the discarded stems are left to
the cache, which is disposable by design (`cache/` is never authoritative).

**Applying the result.** The `JobOutput::StemsSeparated` arm of `finish` calls `apply_separation`, which
refuses anything but exactly one stem of each `StemKind` (a protocol violation becomes a job failure). It
then adds all four to a clone of the project and does `apply_project` + `commit_edit(snapshot, events)`:
**one** undo step. Event order: `JobFinished`, four `StemAdded`, one `ProjectChanged`, then `HistoryChanged`
(appended by `commit_edit`), and four `request_peaks` calls. Undo removes all four; the existing
`removed_audio` machinery removes their files when the undo is gone. The epoch check applies as for imports:
a result that arrives after the project was closed or replaced is dropped.

## 4. The helper

`apps/separate`, binary `infamous-separate`.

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
{"event":"done","stems":[{"kind":"drums","path":"/tmp/…/drums.wav"}, …]}
{"event":"error","code":"source-too-long","message":"…","limit":600,"actual":872}
```

**Error codes** (the adapter maps a code to a typed error; `message` is for display): `source-too-long`
(`limit`, `actual`), `no-gpu`, `bad-input`, `decode`, `internal`. An unknown code becomes
`SeparationError::Protocol`.

Exit code 0 is valid only after `done`. Inside, the helper:

1. Probes the source with symphonia: format readable, **1 or 2 channels** (mono is duplicated; more than two
   is `bad-input`), duration ≤ `--max-seconds` — refused **before decoding the whole file**.
2. Decodes to two `Vec<f32>` at the source's native rate, and re-checks the decoded length against the cap.
3. Loads the weights with `Demucs::from_bytes(ModelOptions::FourStem, bytes, device)`; emits `phase: warmup`
   before `warmup()` when the autotune cache is empty.
4. Runs `separate_with_listener` with a listener that emits `progress` from `ChunkStarted/ChunkDone`.
   `demucs-core` resamples to its 44.1 kHz internally and back to the **input** rate, so the helper passes the
   source rate and receives stems at that rate; it does no resampling of its own. Cancellation in the helper is
   unnecessary: the parent kills the process group.
5. Writes one stereo WAV per stem (f32, source rate) into `--out`, named `<kind>.wav` — **the job**, not the
   helper, gives the files their user-facing names — then emits `done`.

The helper does not read settings, does not know the project, and never downloads anything.

**Location and version.** The desktop resolves the binary next to the executable, exactly as it resolves
`bundled_plugins`, and passes the path to `SubprocessSeparator::new(program)`. The adapter runs `--version`
once at construction (cheap: no weights), logs the version, and refuses a protocol mismatch with
`HelperOutdated`. A missing binary is `HelperMissing` before any spawn.

## 5. Weights: provenance, consent, verification

- **Conversion (once, by us):** run `demucs-rs`'s `bench/dump_checkpoints.py` against the official
  `facebookresearch/demucs` `htdemucs` checkpoint, producing `htdemucs.safetensors`.
- **Licence gate:** before the file is published, the plan's first task confirms that the checkpoint may be
  redistributed. If it may not, we do not host it: the store points at the official URL instead, and the
  consent dialog names that URL. This is a gate, not a later check.
- **Hosting:** the file is a release asset of this repository, with its sha256 and size recorded.
- **Constants:** `crates/adapters/separation/src/models.rs` holds `MODEL_ID`, `REVISION_LABEL`, `URL`,
  `SHA256`, `SIZE`, `LICENCE`. They are filled from the conversion task's output and pinned in the source.
- **Store:** `HttpModelStore::new(models_dir, …)`. `status()` is a file existence check. `ensure()` hashes a
  cached file and re-downloads on mismatch; a download streams to `<file>.part` through `ureq` (rustls), is
  capped at `SIZE + 1 MiB`, has a 30-minute transfer deadline, hashes while writing, and renames atomically
  only after the hash matches. Every failure and cancel deletes the part file.
- **Cache dir:** `apps/desktop/src/paths.rs` gains a cache directory (`XDG_CACHE_HOME`, else `~/.cache`) and
  `models_dir()` → `<cache>/infamous-audio/models/`. The adapter takes the directory as a constructor
  argument, so it holds no platform logic.
- **Consent:** see section 6. Nothing is downloaded without the user's click.

## 6. UI

- **Entry point (new UI, not an existing menu):** each mixer strip gains a small `⋯` button that opens a
  popup, built on Vizia's `PopupEvent` like the toolbar's `Dropdown`. Its one item is **"Separate into
  stems…"**, disabled when the stem has no audio. `M ▾` keeps its current behaviour (select the stem and open
  the Rack tab); it does not become a menu.
- **Consent:** before the command is sent, the desktop asks `SeparationModels::info()` and `status()`.
  `Missing` opens a modal that states: what (HTDemucs v4 weights), how big (`info().size`), from where
  (`info().url`), under which licence (`info().licence`), and where it is stored (`models_dir()`).
  **Download** sends the command; **Cancel** closes the modal and does nothing. Consent is per first use,
  remembered by the file's presence.
- **Progress, status and cancel:** the job appears wherever jobs already appear, labelled
  `Separate <stem>`; `JobStatus` shows "Downloading model 34 %", "Verifying model", "Preparing GPU (first
  run)"; cancel uses the existing `Command::CancelJob`.
- **Result:** four new strips, four lanes, four waveforms (peaks arrive as for any stem). The source stem is
  untouched.
- **Failures:** the existing job-failure surface, with the messages of section 7.

## 7. Errors

Every row leaves the project exactly as it was.

| Situation | Behaviour | User-facing message |
|---|---|---|
| Weights missing, consent declined | No job is sent | — (modal closes) |
| Weights missing but the command was sent | Job fails before spawning | "The separation model is not installed" |
| Download fails / offline | Part file deleted | "Could not download the separation model: <reason>" |
| Checksum mismatch | Part file deleted, nothing cached | "The separation model did not match its checksum" |
| Cached file corrupt but right-sized | Hash check fails, re-download | (transparent; on repeated failure, the checksum message) |
| Another separation is running | Second job fails at once | "Another separation is already running" |
| Source longer than the cap | Refused by the command, else by the helper | "This mix is `<m:ss>`; separation is limited to `<m:ss>`" |
| No usable GPU adapter | Helper exits `no-gpu` | "Separation needs a GPU with Vulkan or Metal" |
| Helper binary missing | Adapter refuses before spawning | "The separation helper is missing from this installation" |
| Helper protocol mismatch | Adapter refuses at construction | "The separation helper is out of date; reinstall the app" |
| Unreadable / empty / >2-channel source | Helper exits `bad-input` | "This file cannot be separated: <reason>" |
| Helper crashes (`SIGSEGV`, OOM-kill) | Non-zero exit, no `done` line; group killed | "The separation helper stopped unexpectedly (exit N)" |
| Helper hangs | No `progress` line for 15 min → kill group | "Separation stopped responding" |
| Garbage on stdout / oversized line | Protocol error; stdout capped at 1 MiB | "The separation helper sent an unexpected reply" |
| Cancel | Process group killed, temp dir deleted | Job cancelled |
| One of four imports fails | Imported `audio/` files discarded; job fails atomically | The import's reason |
| Project closed mid-job | Epoch check drops the result (as for imports) | — |

## 8. Limits and numbers

- **600 s** source cap, checked by the command (prepared frame count, when known) and by the helper (probed
  duration, then decoded length). The same constant is in both.
- **≈1.8 GB** peak helper RAM at the cap — documented in the user guide, not hidden.
- **1 MiB** stdout cap; **15 min** without a `progress` line → kill. Warmup does not reset it: a legitimate
  warmup is minutes, not fifteen, and chunk progress arrives throughout a real run.
- **One separation at a time**, second request fails `Busy` (S11).
- **84 MB** weights, one file, no resume; **30 min** download deadline; **+1 MiB** size guard.
- Progress: download/verify 0–15 %, separation 15–85 %, imports 85–100 %.
- Temp audio lives under `<project>/cache/separation/<epoch>-<n>/`, removed on every outcome.

## 9. Testing

| Layer | How |
|---|---|
| `application` | Fake `StemSeparator` + fake model store. Four stems in **one** undo step; undo removes all four; cancel and failure leave the project identical; no project / unknown stem / stem without audio / no separator / over-cap stem refused; `Busy` surfaces as a failure; a result missing a kind or repeating one is refused; epoch drop; a failed separation does **not** emit `StemUnavailable` for the source |
| `adapters/separation` | **Fake helper shell scripts**, as the plugin-scanner tests do: happy path, each error code, crash (`kill -SEGV $$`), hang (watchdog fires), stdout flood (cap), cancel kills the group **and a forked descendant**, cancel before spawn, `Busy` while another run holds the slot, discarded imports after a failure. Model store: local HTTP server, sha256 mismatch, corrupt-but-right-sized cache, atomic rename, transfer deadline, cancel deletes the part file |
| `adapters/audio-files` | `discard` removes a file inside `audio/`, refuses `../` and an absolute path outside it, logs instead of failing |
| `apps/separate` | Arg parsing, duration probe and cap refusal, mono duplication and >2-channel refusal, protocol emission, exit codes, `--version` — all without weights, on generated WAVs |
| Opt-in smoke test | `#[ignore]`, `INFAMOUS_SEPARATION_WEIGHTS` env var, `cpu` feature: real weights on a synthetic mix; four stems, stem sum ≈ source, native-rate round trip, cap enforced. Never in CI |
| `apps/desktop` | Headless model tests: the popup item is present and disabled without audio; the consent modal renders the model's size/URL/licence; four strips after a fake separation; undo empties them; `JobStatus` text reaches the model. The final headless walk covers import → separate (fake helper) → four lanes → undo |

No golden files for model output: there is no deterministic target, and `demucs-core` already owns
stem-sum validation (`tests/stem_sum.rs`).

## 10. Risks

1. **Weights redistribution terms** — the publishing gate in section 5. Fallback: official URL, no re-hosting.
2. **`demucs-core` is 0.1.0 and must be verified end to end** — Task 0 runs it on a real file and records
   wall time, peak RAM, the native-rate round trip and whether wgpu initialises. Pinned commit; fork-to-our-org
   is the agreed escape hatch; vendoring last.
3. **Burn + wgpu build weight** — minutes of compile time and tens of MB in the helper; confined to
   `apps/separate`, which is out of `default-members`, so the normal build and test loop is unaffected.
4. **No GPU on some Linux setups** (VMs, old drivers, remote desktops) — the feature is unavailable there in
   v1, with a clear error; the `cpu` fallback is a follow-up.
5. **≈1.8 GB at the cap** on small machines — documented; lowering the cap is one constant.
6. **First run is slow** (shader warmup/autotune) — surfaced through `JobStatus`, never silent.
7. **Merge conflicts with 6a/6b** in `application/{command,event,job_ports,lib}.rs` and desktop wiring —
   the two new crates are conflict-free; the shared edits are kept minimal and land last.

## 11. Sequencing (input for the plan)

1. **Task 0 — gate and spike:** verify the repo and toolchain; convert the weights; confirm the licence;
   build the helper against `demucs-core`; run a 30 s file through it on the development machine and record
   wall time, peak RAM, the native-rate round trip and whether wgpu initialises. Stops the plan if the licence
   forbids hosting or the spike fails.
2. Ports, types, events, `discard` and the fakes (application).
3. Model store adapter (info, status, hashing, download, atomic cache).
4. Subprocess adapter (protocol, process group, watchdog, cancel, `Busy`) — tested with fake helpers.
5. Helper skeleton (args, probe, cap, protocol) with the `cpu` feature.
6. Helper inference (demucs-core, warmup, progress, WAVs).
7. Session: command, job, atomic import, one undo step.
8. Desktop: cache dir, wiring, model status, consent modal, popup item, `JobStatus` rendering.
9. Headless walk, user guide, and the sub-project 8 review.
