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

## Decisions

| # | Decision | Rationale |
|---|---|---|
| S1 | **Scope is separation only**: four stems, `htdemucs`, no removal, no extra models, no CLI, no version management | Chosen by the user; keeps the sub-project near sub-project 5's size and isolates the risky parts (GPU, model provenance) |
| S2 | **The ML code runs in a bundled helper subprocess**, not in-process and not a downloaded executable | Chosen by the user. Crash isolation for GPU drivers, a slim main binary, and the helper is *code we ship* (versioned with the app), so no download/signing/update machinery is needed. Reuses the plugin scanner's process-group kill (`crates/adapters/plugins/src/process_scanner.rs`). Deviates from the overview's in-process `adapters/separation → demucs-rs` sketch; recorded here deliberately |
| S3 | **Weights are converted by us from the official checkpoint and hosted as our release asset**, sha256-pinned, downloaded only after consent | Chosen by the user. Full provenance; nothing third-party at runtime. demucs-rs's default path downloads from a third-party Hugging Face mirror with no checksum and is **not** used |
| S4 | **`demucs-core` is a commit-pinned git dependency**; fork to `Hai-Fai-Solutions/demucs-rs` if we need a patch; vendoring is the last resort | Matches the Vizia pattern; `deny.toml` gains one `allow-git` entry. Pinning makes upstream churn harmless |
| S5 | **A 10-minute source cap**, checked by the command when the prepared frame count is known and again by the helper before decoding/GPU work | The library accumulates all stems in RAM (≈1.8 GB peak at 10 min). Checking twice means no spawn for an obviously long file, and a stale helper cannot exceed the cap |
| S6 | **Entry point: a stem already in the project**, via a new per-strip popup; the source stem stays | Chosen by the user. One code path, no file dialog, composes with import. A "Separate file…" wrapper is a later ~10-line addition |
| S7 | **The four results are ordinary stems**, imported through the existing `StemImporter::import` | Naming, hashing, decoding, resampling, caching and peaks come for free; the stems are indistinguishable from imported ones |
| S8 | **One job covers download, separation and import**, and the command carries the consent flag | One progress bar, one cancel button, no second job kind. `allow_model_download: false` is how "no download without a click" is actually enforced |
| S9 | **The helper builds wgpu-only in release** (`cpu` feature for CI/smoke) | Keeps the helper small; a runtime CPU fallback is a follow-up. No GPU adapter gives a clear, coded error naming Vulkan/Metal |
| S10 | **No separation record, no model settings page, no version management in v1** | YAGNI for a first cut; the job log carries the model id, the weights' sha256 and the helper version |
| S11 | **One separation at a time: a second request fails fast with `Busy`** rather than waiting on a lock | Two helpers would double GPU and RAM use. Failing fast keeps cancellation responsive: a job queued behind a lock cannot observe its `CancelToken` (the overview's "GPU queue" is a later, general feature) |

## 1. Pieces

One row per file; every seam a plan must touch is named.

| File | Change |
|---|---|
| `crates/application/src/separation_ports.rs` | **new**: `StemSeparator`, `SeparationModels`, `SeparationRequest`, `SeparatedStem`, `StemKind` (+`parse`), `ModelRef`, `ModelInfo`, `ModelStatus`, `SeparationError` |
| `crates/application/src/session/separation.rs` | **new**: `handle_separation` (the command), the job closure, `apply_separation` |
| `crates/application/src/session/mod.rs` | fields `separator`, `models`, `next_separation`; builder `with_separation(...)`; dispatch for the new command; stale-temp cleanup on project open |
| `crates/application/src/session/import.rs` | one arm in `finish` for `JobOutput::StemsSeparated`, calling `apply_separation` |
| `crates/application/src/command.rs` | `Command::SeparateStem { stem, allow_model_download }` and its `kind()` arm |
| `crates/application/src/error.rs` | `AppError::Separation(SeparationError)` so a refused separation carries the exact message |
| `crates/application/src/job_ports.rs` | `JobKind::SEPARATE`; `JobOutput::StemsSeparated { source, stems: Vec<SeparatedImport> }`; `struct SeparatedImport { kind, imported }`; `JobEvent::Status { id, text }`; `JobContext::status()` and its third callback; `StemImporter::discard` |
| `crates/application/src/event.rs` | `Event::JobStatus { id, text }` |
| `crates/application/src/fakes.rs` | `FakeJobRunner` forwards status; `FakeStemSeparator`, `FakeSeparationModels`, `FakeStemImporter::discard` |
| `crates/application/src/lib.rs` | re-exports |
| `crates/adapters/jobs/src/runner.rs` | `JobContext::new(cancel, progress, status)` and the status event on the channel |
| `crates/adapters/separation` | **new** crate (`default-members`): `SubprocessSeparator`, `HttpModelStore`, `models.rs` constants |
| `crates/adapters/audio-files/src/importer.rs` | `StemImporter::discard` implementation |
| `apps/separate` | **new** workspace member (**not** in `default-members`): binary `infamous-separate`, symphonia decode/probe, `demucs-core`, WAVs, JSON protocol |
| `apps/desktop/src/paths.rs` | cache root + `models_dir()`; `XdgDirs` cache field; macOS and sandbox branches |
| `apps/desktop/src/lib.rs`, `options.rs` | read the cache env var; pass it through the sandbox option |
| `apps/desktop/src/bootstrap.rs` | helper resolution next to `scan_helper` (`EXE_SUFFIX`, `<profile>/deps` fallback) |
| `apps/desktop/src/main.rs` | construct both adapters and call `with_separation(...)` |
| `apps/desktop/src/model/mod.rs`, `model/project.rs` | `JobView.status`; `Event::JobStatus` arm; `StripKey.has_audio` |
| `apps/desktop/src/ui/mod.rs`, `ui/statusbar.rs` | render the job status text |
| `apps/desktop/src/ui/mixer.rs` | the new `⋯` popup on each strip |
| `apps/desktop/src/ui/region_strip.rs` | the third `StripKey` construction site |
| `apps/desktop/src/dialogs.rs` | the consent modal |
| `domain` | **unchanged** — `Project::add_stem` and `StemSource` already express the result |
| workspace / docs | `demucs-core` (pinned git), `ureq` (rustls), `symphonia`/`hound`/`serde_json` in `apps/separate`; `deny.toml` `allow-git`; `xtask`/CI packaging; overview crate tree; `THIRD_PARTY.md` (weights licence) |

## 2. Ports and types (application, no I/O)

```rust
pub enum StemKind { Drums, Bass, Vocals, Other }   // as_str(), parse(&str) -> Option<StemKind>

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
    pub out_dir: PathBuf,     // a directory the job created exclusively for this run
    pub weights: PathBuf,     // verified safetensors
    pub model: ModelRef,
    pub max_seconds: f64,     // the cap (S5); the helper enforces it as well
}

pub struct SeparatedStem { pub kind: StemKind, pub path: PathBuf }

pub trait StemSeparator: Send + Sync {
    /// Blocks the job thread. `progress` is 0…1; `status` is the human line for long phases.
    fn separate(&self, request: &SeparationRequest, cancel: &CancelToken,
                progress: &mut dyn FnMut(f32), status: &mut dyn FnMut(&str))
        -> Result<Vec<SeparatedStem>, SeparationError>;
}

pub trait SeparationModels: Send + Sync {
    fn info(&self) -> ModelInfo;
    fn status(&self) -> ModelStatus;            // existence only — cheap for the UI thread
    fn ensure(&self, cancel: &CancelToken, progress: &mut dyn FnMut(f32),
              status: &mut dyn FnMut(&str)) -> Result<PathBuf, SeparationError>;
}

pub enum SeparationError {
    ModelMissing,
    Download { message: String },
    ChecksumMismatch,
    Busy,
    HelperMissing,
    HelperOutdated { found: u32, expected: u32 },
    SourceTooLong { limit: f64, actual: f64 },
    NoGpu { message: String },
    BadSource { message: String },              // unreadable, empty, >2 channels, decode failure
    HelperFailed { exit: Option<i32>, signal: Option<i32>, message: String },
    HelperUnresponsive,
    Protocol { message: String },
}
```

`JobContext` gains a status callback, so any job can emit text:

```rust
impl JobContext {
    pub fn report(&self, fraction: f32);
    pub fn status(&self, text: &str);       // -> JobEvent::Status -> Event::JobStatus
}
```

`StemKind` lives in `application`, not `domain`: the project never stores a separation vocabulary, only
ordinary stems. `SeparationError`'s `Display` renders the section 7 messages verbatim; raw detail goes to the
log.

**Kind mapping has exactly one owner: the helper.** It emits `StemId::as_str()` values from `demucs-core`
(`drums`, `bass`, `other`, `vocals`); the adapter parses them with `StemKind::parse` and an unknown string is
`Protocol`. `StemKind`'s declaration order (drums, bass, vocals, other) is only the display/import order.

## 3. Command, job and the session flow

```rust
Command::SeparateStem { stem: StemId, allow_model_download: bool }
JobKind::SEPARATE = JobKind("separate-stem")
JobOutput::StemsSeparated { source: StemId, stems: Vec<SeparatedImport> }   // in job_ports.rs
```

**Refusals** (`AppError`), all before any job exists:

- no project open → `AppError::NoProject`;
- the project has no folder on disk (`repository.audio_dir()`/`cache_dir()` fail, e.g. an anonymous project);
- unknown stem, or a stem without `audio_file`;
- no separator configured;
- the prepared frame count is known and exceeds the cap → `AppError::Separation(SourceTooLong { .. })`,
  whose `Display` is exactly the section 7 message.

The command does **not** check the model. `allow_model_download` is the consent: with `false`, a missing model
is `ModelMissing`; with `true`, the job downloads it.

The command resolves, on the main thread, everything the closure needs — `source = audio_dir / audio_file`,
`audio_dir`, `cache_dir`, `rate`, the source file's name stem, and the temp-dir path — then submits with
`start()` (never `start_for(…, Some(source), …)`: a failure must not mark the untouched source
`StemUnavailable`).

`out_dir = cache_dir / "separation" / format!("{}-{}-{}", pid, epoch, n)` where `n` is `next_separation`,
incremented per command. The job creates it with `create_dir` (**not** `create_dir_all`): an existing path is
an error, so a name collision can never mix files. The session also removes stale
`<project>/cache/separation/*` when a project is opened (the cache is disposable).

The job, in order:

1. `create_dir(out_dir)`; fail → job fails. Status: "Preparing".
2. If `allow_model_download`: `ensure()` (0–15 %), with status "Verifying model" or "Downloading model N %".
   Else: `status() == Missing` → `ModelMissing`. A cached file is **hashed on every run** (84 MB, a fraction of
   a second) and re-downloaded only when `allow_model_download` is set, otherwise `ChecksumMismatch`.
3. `separate()` — 15–85 %. A second concurrent run returns `Busy` immediately (S11). Status from the helper's
   `phase` line ("Preparing GPU (first run)").
4. Validate the result **before importing anything**: exactly one stem per `StemKind` and every path inside
   `out_dir`, else `Protocol` and the job fails with nothing imported.
5. For each stem in `StemKind` order: rename `out_dir/<kind>.wav` to `out_dir/<source file stem> - <kind>.wav`,
   then `StemImporter::import()` — 85–100 %, a quarter of the span each. The importer derives the stem name from
   the file name, so the project gains `mix - drums`, `mix - bass`, `mix - vocals`, `mix - other` (with the
   importer's usual `-2` suffix on collision). The source file name is already sanitised by the importer that
   created it; the stem's **display** name is never used, so `a/b` or `..` cannot reach a path.
6. Delete `out_dir` — always, on success, failure and cancel.
7. Return `JobOutput::StemsSeparated { source, stems }`.

**Atomicity.** If step 5 fails part-way, the job calls `StemImporter::discard(file_name, audio_dir)` for every
stem it already imported and returns the failure; no `JobOutput` is produced, so the session adds nothing.
Cache entries written for discarded stems are left to the cache, which is disposable by design.

**`StemImporter::discard`** mirrors `MixExporter::discard`: `fn discard(&self, file_name: &str, audio_dir: &Path)`.
`file_name` is a **bare file name** (the job takes `Path::new(imported.audio_file).file_name()`), never a
project-relative path; the implementation refuses a name containing a separator or `..`, joins it to
`audio_dir`, removes it, and logs a failure instead of returning one.

**Applying the result.** The `finish` arm calls `apply_separation`, which requires exactly one stem per kind
(a defensive duplicate of step 4); if that ever fires it discards all four through `self.importer` and reports a
job failure, so the "nothing changes" guarantee still holds. On success it adds all four to a clone, then
`apply_project` + `commit_edit(snapshot, events)`: **one** undo step. Event order: `JobFinished`, four
`StemAdded`, one `ProjectChanged`, `HistoryChanged` (appended by `commit_edit`), and four `request_peaks`
calls. Undo removes all four; the existing `removed_audio` machinery removes their files when the undo is gone.
The epoch check drops a result that arrives after the project was closed or replaced.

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
{"event":"done","stems":[{"kind":"drums","path":"<out>/drums.wav"}, …]}
{"event":"error","code":"source-too-long","message":"…","limit":600,"actual":872}
```

**Error codes → `SeparationError`** (the adapter maps by code; an unknown code is `Protocol`):

| code | variant |
|---|---|
| `source-too-long` (`limit`, `actual`) | `SourceTooLong` |
| `no-gpu` | `NoGpu` |
| `bad-input` | `BadSource` |
| `decode` | `BadSource` |
| `internal` | `HelperFailed` |

A non-zero exit with a valid `error` line yields the typed error (the exit code goes to the log); a non-zero
exit without one yields `HelperFailed { exit, signal, message: "…" }`; exit 0 without `done` yields `Protocol`.

Inside, the helper:

1. Probes the source with symphonia: format readable, **1 or 2 channels** (mono is duplicated; more is
   `bad-input`), duration ≤ `--max-seconds` — refused **before decoding the whole file**.
2. Decodes to two `Vec<f32>` at the source's native rate and re-checks the decoded length against the cap.
3. Loads the weights with `Demucs::from_bytes(ModelOptions::FourStem, bytes, device)`; emits `phase: warmup`
   before `warmup()` when the autotune cache is empty.
4. Runs `separate_with_listener`; the listener emits `progress` from `ChunkStarted/ChunkDone` and maps each
   stem with `StemId::as_str()`. `demucs-core` resamples to its 44.1 kHz internally and back to the **input**
   rate, so the helper does no resampling of its own. Cancel is the parent killing the process group.
5. Writes one stereo WAV per stem (f32, source rate) as `<out>/<kind>.wav` — **the job** gives the files their
   user-facing names — then emits `done`.

The helper does not read settings, does not know the project, and never downloads anything.

**Location and version.** `apps/desktop/src/bootstrap.rs` resolves the binary next to the executable with the
same `EXE_SUFFIX` and `<profile>/deps` fallback it already uses for `scan_helper`, and `Paths` gains a
`separate_helper` field so tests can point at a fake. `SubprocessSeparator::new(program)` is **infallible**: it
stores the path and probes `--version` lazily on the first `separate()`, caching the result, so `HelperMissing`,
`HelperOutdated` and a protocol mismatch all surface from `separate()` (and therefore reach the user).

## 5. Weights: provenance, consent, verification

- **Conversion (once, by us):** run `demucs-rs`'s `bench/dump_checkpoints.py` against the official
  `facebookresearch/demucs` `htdemucs` checkpoint, producing `htdemucs.safetensors`.
- **Licence gate — hard:** Task 0 confirms that the checkpoint may be redistributed. If it may not, the
  sub-project **stops** and comes back for a decision. There is no "point at the official URL" fallback: the
  official artifact is a `.th` checkpoint and the helper loads safetensors, so that fallback would not work.
- **Hosting:** the file is a release asset of this repository, with its sha256 and size recorded.
- **Constants:** `crates/adapters/separation/src/models.rs` holds `MODEL_ID`, `URL`, `SHA256`, `SIZE`,
  `LICENCE`. They are filled from the conversion task's output and pinned in the source; the job log records
  `MODEL_ID` and `SHA256`.
- **Store:** `HttpModelStore::new(models_dir)`. `status()` is a file existence check. `ensure()` hashes a cached
  file and re-downloads on mismatch (subject to consent); a download streams to `<file>.part` through `ureq`
  (rustls), is capped at `SIZE + 1 MiB`, has a 30-minute transfer deadline, hashes while writing, and renames
  atomically only after the hash matches. Every failure and cancel deletes the part file.
- **Cache dir:** `apps/desktop/src/paths.rs` gains a cache root that follows the module's existing policy —
  macOS `~/Library/Caches/infamous-audio`, otherwise `XDG_CACHE_HOME/infamous-audio` or
  `~/.cache/infamous-audio`; `Paths::under` (tests) and `Paths::sandboxed` (`--data-dir`) put `models/` inside
  their own root, so a test run never writes into the user's home. `models_dir()` → `<cache>/models/`. The
  adapter takes the directory as a constructor argument and holds no platform logic.
- **Consent:** section 6. No *first-use* download happens without the click; a later re-download of a corrupt
  cached file still requires `allow_model_download`.

## 6. UI

- **Entry point (new UI, not an existing menu):** each mixer strip gains a small `⋯` button that opens a
  popup, built on Vizia's `PopupEvent` like the toolbar's `Dropdown`. Its one item is **"Separate into
  stems…"**, disabled when the stem has no audio. `M ▾` keeps its current behaviour (select the stem and open
  the Rack tab); it does not become a menu. `StripKey` gains `has_audio` (from `stem.source.audio_file`), not
  `ready` — a file that is not yet decoded is still separable.
- **Consent:** before the command is sent, the desktop asks `SeparationModels::info()` and `status()`. `Missing`
  opens a modal that states: what (HTDemucs v4 weights), how big (`info().size`), from where (`info().url`),
  under which licence (`info().licence`), and where it is stored (`models_dir()`). **Download** sends the
  command with `allow_model_download: true`; **Cancel** closes the modal and does nothing. `Ready` sends the
  command with `false`.
- **Progress, status and cancel:** the job appears wherever jobs already appear, labelled `Separate <stem>`;
  `JobStatus` shows "Downloading model 34 %", "Verifying model", "Preparing GPU (first run)"; cancel uses the
  existing `Command::CancelJob`.
- **Result:** four new strips, four lanes, four waveforms (peaks arrive as for any stem). The source stem is
  untouched.
- **Failures:** the existing job-failure surface, with the messages of section 7.

## 7. Errors

Every row leaves the project exactly as it was.

| Situation | Behaviour | User-facing message |
|---|---|---|
| Weights missing, consent declined | No command is sent | — (modal closes) |
| Weights missing, `allow_model_download: false` | Job fails before spawning | "The separation model is not installed" |
| Download fails / offline | Part file deleted | "Could not download the separation model: <reason>" |
| Checksum mismatch | Part file deleted, nothing cached | "The separation model did not match its checksum" |
| Cached file corrupt but right-sized | Caught by the hash in `ensure()`; re-download only with consent | the checksum message when consent is absent |
| Another separation is running | Second job fails at once | "Another separation is already running" |
| Source longer than the cap | Refused by the command, else by the helper | "This mix is `<m:ss>`; separation is limited to `<m:ss>`" |
| No usable GPU adapter | Helper exits `no-gpu` | "Separation needs a GPU with Vulkan or Metal" |
| Helper binary missing | `separate()` reports it | "The separation helper is missing from this installation" |
| Helper protocol mismatch | `separate()` reports it | "The separation helper is out of date; reinstall the app" |
| Unreadable / empty / >2-channel / undecodable source | `bad-input` or `decode` | "This file cannot be separated: <reason>" |
| Helper crashes (`SIGSEGV`, OOM-kill) | No `error` line; group killed | "The separation helper stopped unexpectedly (signal N)" / "(exit N)" |
| Helper hangs | No `progress` for 5 min (15 min after `warmup`) → kill group | "Separation stopped responding" |
| Garbage on stdout / oversized line / path outside `out_dir` | `Protocol`; stdout capped at 1 MiB | "The separation helper sent an unexpected reply" |
| Cancel | Process group killed, temp dir deleted | Job cancelled |
| One of four imports fails | Imported `audio/` files discarded; job fails atomically | The import's reason |
| Project closed mid-job | Epoch check drops the result (as for imports) | — |

## 8. Limits and numbers

- **600 s** source cap, checked by the command (prepared frame count, when known) and by the helper (probed
  duration, then decoded length).
- **≈1.8 GB** peak helper RAM at the cap; **≈0.85 GB** temporary disk for the four WAVs at 44.1 kHz (≈1.9 GB
  for a 96 kHz source), under `<project>/cache/separation/`, removed on every outcome.
- **1 MiB** stdout cap. **Watchdog:** no `progress` line for 5 minutes → kill; after a `warmup` phase line, 15
  minutes, because first-run autotune on a slow GPU is the one plausible long silence.
- **One separation at a time**, second request fails `Busy` (S11).
- **84 MB** weights, one file, no resume; **30 min** download deadline; **+1 MiB** size guard.
- Progress: download/verify 0–15 %, separation 15–85 %, imports 85–100 %.
- Temp audio lives under `<project>/cache/separation/<pid>-<epoch>-<n>/`, created exclusively and removed on
  every outcome; stale directories are deleted when a project opens.

## 9. Testing

| Layer | How |
|---|---|
| `application` | Fake `StemSeparator` + fake model store. Four stems in **one** undo step; undo removes all four; cancel and failure leave the project identical; no project / anonymous project / unknown stem / no audio / no separator / over-cap refused; `ModelMissing` without consent and download with it; `Busy`; a result missing or repeating a kind refused with **nothing imported**; `JobEvent::Status` becomes `Event::JobStatus` and is dropped for an unknown or old-epoch job; a failed separation never emits `StemUnavailable` for the source |
| `adapters/separation` | **Fake helper shell scripts**, as the plugin-scanner tests do: happy path, every error code, crash (`kill -SEGV $$`), hang (watchdog), stdout flood (cap), cancel kills the group **and a forked descendant**, cancel before spawn, `Busy` while another run holds the slot, `--version` protocol mismatch. Model store: local HTTP server, sha256 mismatch, corrupt-but-right-sized cache, atomic rename, transfer deadline, cancel deletes the part file |
| `adapters/audio-files` + job path | `discard` removes a bare file inside `audio/`, refuses `../`, a separator and an absolute path, logs instead of failing; a failed import discards the stems already landed |
| `apps/separate` | Arg parsing, duration probe and cap refusal, mono duplication and >2-channel refusal, protocol emission, exit codes, `--version`, and a unit test pinning the four kind strings — all without weights, on generated WAVs |
| Opt-in smoke test | `#[ignore]`, `INFAMOUS_SEPARATION_WEIGHTS` env var, `cpu` feature: real weights on a synthetic mix; four stems, stem sum ≈ source, native-rate round trip, cap enforced. Never in CI |
| `apps/desktop` | Headless model tests: the popup item is present and disabled without audio; the consent modal renders size/URL/licence; four strips after a fake separation; undo empties them; `JobStatus` reaches the model and the status line. The final headless walk covers import → separate (fake helper) → four lanes → undo |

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
7. **Merge conflicts with 6a/6b** in `application/{command,event,job_ports,lib}.rs` and desktop wiring — the two
   new crates are conflict-free; the shared edits are kept minimal and land last.

## 11. Sequencing (input for the plan)

1. **Task 0 — gate and spike:** verify the repo and toolchain; convert the weights; confirm the licence (hard
   gate); build the helper against `demucs-core`; run a 30 s file through it on the development machine and
   record wall time, peak RAM, the native-rate round trip and whether wgpu initialises.
2. Ports, types, events, `JobContext::status`, `StemImporter::discard` and the fakes (application + jobs).
3. Model store adapter (info, status, hashing, download, atomic cache).
4. Subprocess adapter (protocol, process group, watchdog, cancel, `Busy`, path containment) — fake helpers.
5. Helper skeleton (args, probe, cap, protocol) with the `cpu` feature.
6. Helper inference (demucs-core, warmup, progress, WAVs).
7. Session: command, job, atomic import, one undo step, stale-temp cleanup.
8. Desktop: cache dir, helper resolution, wiring, model status, consent modal, strip popup, `JobStatus` rendering.
9. Headless walk, user guide, architecture/THIRD_PARTY updates, and the sub-project 8 review.
