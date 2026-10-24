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
  pinned sha256, a first-use **consent dialog**, and a verified, resumable-free download.
- **Progress and cancel** through the existing `JobRunner`/`CancelToken`/`JobContext` ports.
- The result as **one undo step** and four `StemAdded` events.
- A **10-minute source cap**, checked before any GPU work.
- Desktop entry point: **"Separate into stems…" in the mixer strip's popup**.

Out (named so nobody builds them by accident):

- **Removal / "minus X" backing tracks.** Cheap follow-up: it is the sum of the other three stems, and the
  mix bus already sums stems.
- **`htdemucs_6s` (guitar, piano) and `htdemucs_ft` (fine-tuned).** `demucs-core` supports both; adding them
  is a model-registry and UI change, not an architecture change.
- **A release CPU fallback.** The helper ships wgpu-only; the `cpu` feature exists for CI and smoke tests.
- **Model version management**: update banners, rollback, a settings page, mirrors, an offline switch.
- **A CLI command** (`infamous separate`).
- **Streaming separation** for sources longer than the cap.
- **Separating the master bus, a region, or the live mix.** The source is always one existing stem's audio file.
- **A separation record file** next to the outputs. The stems are ordinary stems; the job log records the
  model id and the helper version.
- **Cloud separation.** The `StemSeparator` port leaves room for a hosted adapter, which is not built.

## Decisions

| # | Decision | Rationale |
|---|---|---|
| S1 | **Scope is separation only**: four stems, `htdemucs`, no removal, no extra models, no CLI, no version management | Chosen by the user; keeps the sub-project near sub-project 5's size and isolates the risky parts (GPU, model provenance) |
| S2 | **The ML code runs in a bundled helper subprocess**, not in-process and not a downloaded executable | Chosen by the user. Crash isolation for GPU drivers, a slim main binary, and the helper is *code we ship* (versioned with the app), so no download/signing/update machinery is needed. Reuses the plugin scanner's proven process-group kill (`crates/adapters/plugins/src/process_scanner.rs`). Deviates from the overview's in-process `adapters/separation → demucs-rs` sketch; recorded here deliberately |
| S3 | **Weights are converted by us from the official checkpoint and hosted as our release asset**, sha256-pinned, downloaded only after consent | Chosen by the user. Full provenance; nothing third-party at runtime. The demucs-rs default path downloads from a third-party Hugging Face mirror with no checksum and is **not** used |
| S4 | **`demucs-core` is a commit-pinned git dependency**; fork to `Hai-Fai-Solutions/demucs-rs` if we need a patch; vendoring is the last resort | Matches the Vizia pattern; `deny.toml` gains one `allow-git` entry. Pinning makes upstream churn harmless |
| S5 | **A 10-minute source cap**, enforced by the helper before decoding/GPU work | The library accumulates all stems in RAM (≈1.8 GB peak at 10 min). A cap is honest and is one constant |
| S6 | **Entry point: a stem already in the project**, via the mixer strip's popup; the source stem stays | Chosen by the user. One code path, no file dialog, composes with import. A "Separate file…" wrapper is a later ~10-line addition |
| S7 | **The four results are ordinary stems**, imported through the existing `StemImporter::import` | Naming, hashing, decoding, resampling, caching and peaks come for free; the stems are indistinguishable from imported ones |
| S8 | **One job covers download, separation and import** | One progress bar, one cancel button, no second job kind. The download is 0–15 %, separation 15–85 %, imports 85–100 % |
| S9 | **The helper builds wgpu-only in release** (`cpu` feature for CI/smoke) | Keeps the helper small; a runtime CPU fallback is a follow-up. No GPU adapter gives a clear error naming Vulkan/Metal |
| S10 | **No separation record, no model settings page, no version management in v1** | YAGNI for a first cut; the job log carries the model id and helper version |
| S11 | **One separation at a time**, serialized by a lock in the adapter | Two helpers would double GPU and RAM use; a waiting job is better than a failed one |

## 1. Pieces

| Crate | New or changed |
|---|---|
| `crates/application` | **new** `separation_ports.rs`: `StemSeparator`, `SeparationModels`, `SeparationRequest`, `SeparatedStem`, `StemKind`, `ModelRef`, `SeparationError`, `ModelStatus`; **new** `session/separation.rs`: the command, the job, applying the result; one variant each in `command.rs`, `job_ports.rs`; `lib.rs` re-exports |
| `crates/adapters/separation` | **new** crate: `SubprocessSeparator` (spawn, JSON lines, process group, watchdog), `HttpModelStore` (URL/sha256/size constants, atomic verified download) |
| `apps/separate` | **new** workspace member, binary `infamous-separate`: symphonia decode + duration probe, `demucs-core` inference, WAV writing, JSON protocol. **Excluded from `default-members`** so `cargo test` never compiles Burn |
| `apps/desktop` | wiring in the composition root; the model-status query before the command; consent modal; the strip popup item; job label and progress |
| `crates/adapters/plugins` | **unchanged** — the process-group helper is the pattern to copy, not a dependency |
| `domain` | **unchanged** — `Project::add_stem` and `StemSource` already express the result |
| workspace | `demucs-core` (pinned git), `burn` backends only in `apps/separate`, `symphonia`/`hound`/`serde_json` in `apps/separate`; `deny.toml` `allow-git` entry; `xtask`/CI packaging of the helper |

## 2. Ports and types (application, no I/O)

```rust
/// The four HTDemucs v4 stems. A separation vocabulary, not project data.
pub enum StemKind { Drums, Bass, Vocals, Other }   // as_str(): "drums" | "bass" | "vocals" | "other"

pub struct ModelRef { pub id: String, pub revision: String }   // "htdemucs" / the weights' revision

pub struct SeparationRequest {
    pub source: PathBuf,      // the stem's file in audio/, any format symphonia reads
    pub out_dir: PathBuf,     // empty temp dir the helper writes into
    pub weights: PathBuf,     // verified safetensors
    pub model: ModelRef,
    pub max_seconds: f64,     // the cap (S5); the helper enforces it as well
}

pub struct SeparatedStem { pub kind: StemKind, pub path: PathBuf }

pub enum ModelStatus { Missing, Ready }

pub trait StemSeparator: Send + Sync {
    /// Blocks the job thread; cooperative in `cancel`; `progress` is 0…1 within the separation.
    fn separate(&self, request: &SeparationRequest, cancel: &CancelToken,
                progress: &mut dyn FnMut(f32)) -> Result<Vec<SeparatedStem>, SeparationError>;
}

pub trait SeparationModels: Send + Sync {
    /// A file existence (and size) check; cheap enough for the UI thread.
    fn status(&self) -> ModelStatus;
    /// Downloads, verifies and caches; returns the file's path.
    fn ensure(&self, cancel: &CancelToken,
              progress: &mut dyn FnMut(f32)) -> Result<PathBuf, SeparationError>;
}

pub enum SeparationError {
    ModelMissing,
    Download { message: String },
    ChecksumMismatch,
    HelperMissing,
    SourceTooLong { limit: f64, actual: f64 },
    NoGpu { message: String },
    HelperFailed { exit: Option<i32>, message: String },
    HelperUnresponsive,
    Protocol { message: String },
    Port(PortError),
}
```

`StemKind` lives in `application`, not `domain`: the project never stores a separation vocabulary, only
ordinary stems. `SeparationError` renders user-facing messages (section 7) and keeps raw detail for the log.

## 3. Command, job and the session flow

```rust
Command::SeparateStem { stem: StemId }
JobKind::SEPARATE = JobKind("separate-stem")
JobOutput::StemsSeparated { source: StemId, stems: Vec<ImportedStem> }   // exactly four, in kind order
```

No new `Event`: the UI learns the result from `Event::JobFinished`, four `Event::StemAdded` and one
`Event::ProjectChanged`. The job's label is `"Separate <stem name>"`.

The command is refused (`AppError::Project`/`AppError::Port`) when: no project is open, the stem does not
exist, the stem has no `audio_file`, or no separator is configured. It does **not** check the model — that is
the desktop's consent step (section 6); the job reports `ModelMissing` if it is still absent.

The job (a `JobSpec` closure on a pool thread), in order:

1. Resolve `source = audio_dir / stem.source.audio_file`, `out_dir = cache_dir / "separation" / "<job id>"`,
   create `out_dir` empty, and resolve `rate` and the stem's display name. The session passes what the
   closure needs; nothing of the open project crosses into the thread.
2. `SeparationModels::ensure()` — if already cached this returns at once and reports 1.0; otherwise the
   download is 0–15 % of the job. `CancelToken` aborts the transfer and deletes the partial file.
3. `StemSeparator::separate()` — 15–85 %. The adapter serializes (S11), spawns the helper, and maps its
   progress lines onto that span.
4. For each of the four `SeparatedStem`s, in kind order: name the temp file `<stem name> - <kind>.wav`,
   then `StemImporter::import()` into `audio/` — 85–100 %, a quarter of the span per stem. The importer
   derives the stem name from the file name, so the project gains `mix - drums`, `mix - bass`,
   `mix - vocals`, `mix - other` (with the importer's usual `-2` suffixes on a collision).
5. Delete `out_dir` — always, on success, failure and cancel.
6. Return `JobOutput::StemsSeparated { source, stems }`.

**Atomicity.** If step 4 fails part-way, the job deletes the `audio/` files it already imported (it knows
their relative paths from the imported results) and returns the failure; no `JobOutput` is produced, so the
session adds nothing. Cache entries written for the discarded stems are left to the cache, which is
disposable by design (`cache/` is never authoritative).

**Applying the result.** `SessionHandler::finish` matches `JobOutput::StemsSeparated` and adds all four
stems to a clone of the project, then `apply_project` + `commit_edit(snapshot, events)`: **one** undo step,
four `StemAdded`, one `ProjectChanged`, and four `request_peaks` calls (one per new stem). Undo removes all
four; the existing `removed_audio` machinery then removes their files when the undo is gone. The epoch check
applies as for imports: a result that arrives after the project was closed or replaced is dropped.

## 4. The helper

`apps/separate`, binary `infamous-separate`.

```
infamous-separate --input <file> --out <dir> --weights <file> --model htdemucs --max-seconds 600
```

stdout carries protocol only, one JSON object per line; logs go to stderr (captured by the adapter and
written to our log files):

```jsonc
{"event":"phase","phase":"warmup"}                                  // first run: shader/autotune warmup
{"event":"progress","fraction":0.42}                                // 0…1 over the chunks
{"event":"done","stems":[{"kind":"drums","path":"/tmp/…/mix - drums.wav"}, …]}
{"event":"error","message":"this mix is 14:32; separation is limited to 10:00"}
```

Exit code 0 is only valid after `done`. Inside, the helper:

1. Probes the source with symphonia: format readable, stereo (mono is duplicated to both channels),
   duration ≤ `--max-seconds` — **refused before decoding the whole file**.
2. Decodes to two `Vec<f32>` at the source's native rate.
3. Loads the weights with `Demucs::from_bytes(ModelOptions::FourStem, bytes, device)`; emits `phase: warmup`
   before `warmup()` when the autotune cache is empty.
4. Runs `separate_with_listener` on a `ForwardListener` that emits `progress` from `ChunkStarted/ChunkDone`
   and maps `is_cancelled` to false (cancel is the parent killing the process group).
5. Writes one stereo WAV per stem (f32, source rate) into `--out`, named `<source stem> - <kind>.wav`, then
   emits `done`.

The helper does not read settings, does not know the project, and never downloads anything.

## 5. Weights: provenance, consent, verification

- **Conversion (once, by us):** run `demucs-rs`'s `bench/dump_checkpoints.py` against the official
  `facebookresearch/demucs` `htdemucs` checkpoint, producing `htdemucs.safetensors`.
- **Licence gate:** before the file is published, the plan's first task confirms that the checkpoint may be
  redistributed. If it may not, we do not host it: the store points at the official URL instead, and the
  consent dialog names that URL. This is a gate, not a later check.
- **Hosting:** the file is a release asset of this repository, with its sha256 and size recorded.
- **Constants:** `crates/adapters/separation/src/models.rs` holds `MODEL_ID`, `REVISION`, `URL`, `SHA256`,
  `SIZE`. They are filled from the conversion task's output and pinned in the source.
- **Store:** `HttpModelStore` checks `<cache dir>/models/<id>.safetensors` for existence and size; a missing
  or wrong-sized file is re-downloaded. The download streams to `<file>.part`, hashes while writing, verifies
  sha256 before an atomic rename, and deletes the part file on any failure or cancel. No resume in v1.
- **Cache dir:** the app's platform cache directory (`~/.cache/infamous-audio/models/` on Linux), resolved by
  the desktop's existing `paths` module.
- **Consent:** see section 6. Nothing is downloaded without the user's click.

## 6. UI

- **Entry point:** the mixer strip's existing popup ("M ▾" pattern, Vizia `PopupEvent`) gains an item
  **"Separate into stems…"**, disabled when the stem has no audio. The toolbar's popup is the pattern; no new
  global chrome.
- **Consent:** before the command is sent, the desktop asks `SeparationModels::status()`. `Missing` opens a
  modal that states: what (HTDemucs v4 weights), how big (84 MB), from where (the release URL), under which
  licence, and where it is stored. **Download** sends the command; **Cancel** closes the modal and does
  nothing. The consent is per first use, remembered by the file's presence.
- **Progress and cancel:** the job appears wherever jobs already appear, labelled `Separate <stem>`; cancel
  uses the existing `Command::CancelJob`. The warmup phase shows as the job's status text.
- **Result:** four new strips, four lanes, four waveforms (peaks arrive as for any stem). The source stem is
  untouched.
- **Failures:** the existing job-failure surface, with the messages of section 7.

## 7. Errors

Every row leaves the project exactly as it was.

| Situation | Behaviour | User-facing message |
|---|---|---|
| Weights missing, consent declined | No job is sent | — (modal closes) |
| Download fails / offline | Part file deleted | "Could not download the separation model: <reason>" |
| Checksum mismatch | Part file deleted, nothing cached | "The separation model did not match its checksum" |
| Source longer than the cap | Helper refuses before decoding; job fails | "This mix is 14:32; separation is limited to 10:00" |
| No usable GPU adapter | Helper exits with its own message | "Separation needs a GPU with Vulkan or Metal" |
| Helper binary missing | Adapter refuses before spawning | "The separation helper is missing from this installation" |
| Helper crashes (`SIGSEGV`, OOM-kill) | Non-zero exit, no `done` line; group killed | "The separation helper stopped unexpectedly (exit N)" |
| Helper hangs | No stdout line for 5 minutes → kill group | "Separation stopped responding" |
| Garbage on stdout / oversized line | Protocol error; stdout capped at 1 MiB | "The separation helper sent an unexpected reply" |
| Cancel | Process group killed, temp dir deleted | Job cancelled |
| One of four imports fails | Imported `audio/` files deleted; job fails atomically | The import's reason |
| Project closed mid-job | Epoch check drops the result (as for imports) | — |

## 8. Limits and numbers

- **600 s** source cap, checked twice (probed duration, then decoded length); the same constant is in the
  application request and the helper, so a stale helper cannot exceed it.
- **≈1.8 GB** peak helper RAM at the cap — documented in the user guide, not hidden.
- **1 MiB** stdout cap; **5 min** no-output watchdog (reset by `phase` and `progress` lines, so a slow first
  warmup is not killed).
- **One separation at a time** (S11).
- **84 MB** weights, one file, no resume.
- Progress: download 0–15 %, separation 15–85 %, imports 85–100 %.

## 9. Testing

| Layer | How |
|---|---|
| `application` | Fake `StemSeparator` + fake model store. Four stems in **one** undo step; undo removes all four; cancel and failure leave the project identical; no project / unknown stem / stem without audio / no separator refused; epoch drop; `StemsSeparated` with fewer or more than four stems is refused as a protocol violation by the session |
| `adapters/separation` | **Fake helper shell scripts**, as the plugin-scanner tests do: happy path, `error` line, crash (`kill -SEGV $$`), hang (watchdog fires), stdout flood (cap), cancel kills the group **and a forked descendant**, atomic cleanup when an import fails. Model store: local HTTP server, sha256 mismatch, atomic rename, cancel during download |
| `apps/separate` | Arg parsing, duration probe and cap refusal, stereo/mono handling, protocol emission and exit codes — all without weights, on generated WAVs |
| Opt-in smoke test | `#[ignore]`, `INFAMOUS_SEPARATION_WEIGHTS` env var, `cpu` feature: real weights on a synthetic mix; four stems, stem sum ≈ source, cap enforced. Never in CI |
| `apps/desktop` | Headless model tests: popup item present and disabled without audio, consent modal flow, four strips after a fake separation, undo empties them. The final headless walk covers import → separate (fake helper) → four lanes → undo |

No golden files for model output: there is no deterministic target, and `demucs-core` already owns
stem-sum validation (`tests/stem_sum.rs`).

## 10. Risks

1. **Weights redistribution terms** — the publishing gate in section 5. Fallback: official URL, no re-hosting.
2. **`demucs-core` is 0.1.0** — pinned commit; fork-to-our-org is the agreed escape hatch; vendoring last.
3. **Burn + wgpu build weight** — minutes of compile time and tens of MB in the helper; confined to
   `apps/separate`, which is out of `default-members`, so the normal build and test loop is unaffected.
4. **No GPU on some Linux setups** (VMs, old drivers, remote desktops) — the feature is unavailable there in
   v1, with a clear error; the `cpu` fallback is a follow-up.
5. **≈1.8 GB at the cap** on small machines — documented; lowering the cap is one constant.
6. **First run is slow** (shader warmup/autotune) — surfaced as a phase, never silent.
7. **Merge conflicts with 6a/6b** in `application/{command,event,job_ports,lib}.rs` and desktop wiring —
   the two new crates are conflict-free; the shared edits are kept minimal and land last.

## 11. Sequencing (input for the plan)

1. **Task 0 — gate and spike:** verify the repo and toolchain; convert the weights; confirm the licence;
   build the helper against `demucs-core`; run a 30 s file through it on the development machine and record
   wall time, peak RAM and whether wgpu initialises. Stops the plan if the licence forbids hosting or the
   spike fails.
2. Ports, types, fakes (application).
3. Model store adapter (download, sha256, atomic cache).
4. Subprocess adapter (protocol, process group, watchdog, cancel) — tested with fake helpers.
5. Helper skeleton (args, probe, cap, protocol) with the `cpu` feature.
6. Helper inference (demucs-core, warmup, progress, WAVs).
7. Session: command, job, atomic import, one undo step.
8. Desktop: wiring, model status, consent modal, popup item, progress.
9. Headless walk, user guide, and the sub-project 8 review.
