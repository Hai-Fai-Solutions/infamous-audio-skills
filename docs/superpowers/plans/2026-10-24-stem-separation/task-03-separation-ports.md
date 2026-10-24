# Task 3 — `application`: separation ports, kinds, errors, messages

> Task 3 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1 · **Shared files:** `application/src/lib.rs`

Spec section 2. Pure types and two ports, no I/O, no other file touched except the re-export. The
error `Display` strings **are** the user-facing messages of spec section 7 — they are tested here so
no later task invents its own wording.

**Files:**
- Create: `crates/application/src/separation_ports.rs`
- Modify: `crates/application/src/lib.rs` (`pub mod separation_ports;` + `pub use separation_ports::{…}`)
- Modify: `crates/application/src/error.rs` (`AppError::Separation`)
- Modify: `crates/application/src/fakes.rs` (`FakeStemSeparator`, `FakeSeparationModels`)

`fakes.rs` is in this task because Task 13's tests need both fakes; `error.rs` because the command
(Section 7, "Command errors") refuses with `AppError::Separation(SeparationError)` — the same shape
as `AppError::Port` but typed.

**Interfaces:**
- `pub const HELPER_PROTOCOL: u32 = 1;`
- `pub const MAX_SEPARATION_SECONDS: f64 = 600.0;`
- `pub enum StemKind { Drums, Bass, Vocals, Other }` — `Copy`, `ALL`, `as_str()`, `parse(&str) -> Option<Self>`
- `pub struct ModelRef`, `ModelInfo`, `SeparationRequest`, `SeparatedStem` — `Debug`, `Clone`, `PartialEq`, `Eq`
- `pub enum ModelStatus { Missing, Ready }` — `Copy`
- `pub trait StemSeparator`, `pub trait SeparationModels`
- `pub enum SeparationError` — `Debug`, `Clone`, `PartialEq`, `Eq`, `thiserror::Error`, with the section 7 texts

- [ ] **Step 1: Write the failing tests** (`separation_ports.rs`):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_kinds_round_trip_through_their_strings() {
        for kind in StemKind::ALL {
            assert_eq!(StemKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(StemKind::ALL.map(StemKind::as_str), ["drums", "bass", "vocals", "other"]);
        assert_eq!(StemKind::parse("guitar"), None);
        assert_eq!(StemKind::parse("Drums"), None);
    }

    #[test]
    fn seconds_are_minutes_and_seconds() {
        assert_eq!(mmss(600), "10:00");
        assert_eq!(mmss(872), "14:32");
        assert_eq!(mmss(5), "0:05");
        assert_eq!(mmss(0), "0:00");
    }

    #[test]
    fn every_error_says_what_the_spec_says() {
        assert_eq!(SeparationError::ModelMissing.to_string(), "The separation model is not installed");
        assert_eq!(SeparationError::ChecksumMismatch.to_string(), "The separation model did not match its checksum");
        assert_eq!(SeparationError::Busy.to_string(), "Another separation is already running");
        assert_eq!(SeparationError::HelperMissing.to_string(), "The separation helper is missing from this installation");
        assert_eq!(SeparationError::HelperOutdated { found: 2, expected: 1 }.to_string(),
                   "The separation helper is out of date; reinstall the app");
        assert_eq!(SeparationError::SourceTooLong { limit_s: 600, actual_s: 872 }.to_string(),
                   "This mix is 14:32; separation is limited to 10:00");
        assert_eq!(SeparationError::NoGpu { message: "no adapter".into() }.to_string(),
                   "Separation needs a GPU with Vulkan or Metal");
        assert_eq!(SeparationError::BadSource { message: "4 channels".into() }.to_string(),
                   "This file cannot be separated: 4 channels");
        assert_eq!(SeparationError::NoAudio.to_string(), "This stem has no audio file");
        assert_eq!(SeparationError::HelperCrashed { exit: None, signal: Some(11), stderr: String::new() }.to_string(),
                   "The separation helper stopped unexpectedly (signal 11)");
        assert_eq!(SeparationError::HelperCrashed { exit: Some(2), signal: None, stderr: String::new() }.to_string(),
                   "The separation helper stopped unexpectedly (exit 2)");
        assert_eq!(SeparationError::HelperFailed { message: "weights".into() }.to_string(),
                   "The separation helper failed: weights");
        assert_eq!(SeparationError::HelperUnresponsive.to_string(), "Separation stopped responding");
        assert_eq!(SeparationError::Protocol { message: "x".into() }.to_string(),
                   "The separation helper sent an unexpected reply");
        assert_eq!(SeparationError::Cancelled.to_string(), "Cancelled");
        assert_eq!(SeparationError::Download { message: "offline".into() }.to_string(),
                   "Could not download the separation model: offline");
    }
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-application separation_ports`; FAIL to compile.

- [ ] **Step 3: Implement**

```rust
//! The two ports of stem separation (spec section 2): the GPU work and the weights cache.
//!
//! Both are implemented by `infamous-adapter-separation`; the job in `session/separation.rs`
//! composes them with the existing `StemImporter`.

use std::path::PathBuf;

use crate::source_ports::CancelToken;   // `job_ports` imports it from there too

/// The helper's protocol version. The binary, the adapter and the tests share it.
pub const HELPER_PROTOCOL: u32 = 1;

/// The source cap. The command's refusal and the helper's `--max-seconds` come from here.
pub const MAX_SEPARATION_SECONDS: f64 = 600.0;

/// The four HTDemucs v4 stems.
///
/// The helper owns the mapping from `demucs-core`'s stem ids to these variants; the declaration
/// order is the display and import order, not the model's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StemKind { Drums, Bass, Vocals, Other }

impl StemKind {
    /// Every kind, in display order.
    pub const ALL: [StemKind; 4] = [StemKind::Drums, StemKind::Bass, StemKind::Vocals, StemKind::Other];

    /// The lowercase name the helper emits and the UI shows.
    pub const fn as_str(self) -> &'static str {
        match self { Self::Drums => "drums", Self::Bass => "bass", Self::Vocals => "vocals", Self::Other => "other" }
    }

    /// The kind of a helper-reported name; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == text)
    }
}

/// The model a request is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRef { pub id: String }

/// What the consent screen states about the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub model: ModelRef,
    pub url: String,
    pub size: u64,
    pub licence: String,
}

/// Whether the weights are on disk. Existence only: hashing happens in `ensure`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelStatus { Missing, Ready }

/// One separation, resolved by the command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparationRequest {
    pub source: PathBuf,
    pub out_dir: PathBuf,
    pub weights: PathBuf,
    pub model: ModelRef,
    pub max_seconds: f64,
}

/// One stem the helper wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparatedStem { pub kind: StemKind, pub path: PathBuf }

/// The GPU work, in a child process.
pub trait StemSeparator: Send + Sync {
    /// Separates `request.source`; blocks the job thread.
    ///
    /// `progress` is 0…1 within the separation; `status` carries the human line of a long phase.
    fn separate(
        &self,
        request: &SeparationRequest,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
        status: &mut dyn FnMut(&str),
    ) -> Result<Vec<SeparatedStem>, SeparationError>;
}

/// The verified weights cache.
pub trait SeparationModels: Send + Sync {
    fn info(&self) -> ModelInfo;
    fn status(&self) -> ModelStatus;
    fn consent_given(&self) -> bool;
    /// `false` verifies an existing file (quarantining a mismatch); `true` downloads or repairs.
    fn ensure(
        &self,
        allow_download: bool,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
        status: &mut dyn FnMut(&str),
    ) -> Result<PathBuf, SeparationError>;
}

/// Why a separation did not happen. `Display` is the user's sentence (spec section 7).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SeparationError {
    #[error("The separation model is not installed")]
    ModelMissing,
    #[error("Could not download the separation model: {message}")]
    Download { message: String },
    #[error("The separation model did not match its checksum")]
    ChecksumMismatch,
    #[error("Another separation is already running")]
    Busy,
    #[error("The separation helper is missing from this installation")]
    HelperMissing,
    #[error("The separation helper is out of date; reinstall the app")]
    HelperOutdated { found: u32, expected: u32 },
    #[error("This mix is {}; separation is limited to {}", mmss(.actual_s), mmss(.limit_s))]
    SourceTooLong { limit_s: u64, actual_s: u64 },
    #[error("Separation needs a GPU with Vulkan or Metal")]
    NoGpu { message: String },
    #[error("This file cannot be separated: {message}")]
    BadSource { message: String },
    #[error("This stem has no audio file")]
    NoAudio,
    #[error("{}", crash_text(.exit, .signal))]
    HelperCrashed { exit: Option<i32>, signal: Option<i32>, stderr: String },
    #[error("The separation helper failed: {message}")]
    HelperFailed { message: String },
    #[error("Separation stopped responding")]
    HelperUnresponsive,
    #[error("The separation helper sent an unexpected reply")]
    Protocol { message: String },
    /// The job was cancelled while a port was working; the job maps this to its cancelled result.
    #[error("Cancelled")]
    Cancelled,
}

fn crash_text(exit: Option<i32>, signal: Option<i32>) -> String {
    match (signal, exit) {
        (Some(s), _) => format!("The separation helper stopped unexpectedly (signal {s})"),
        (None, Some(e)) => format!("The separation helper stopped unexpectedly (exit {e})"),
        (None, None) => "The separation helper stopped unexpectedly".to_owned(),
    }
}

/// `m:ss`, the way the cap message reads.
pub fn mmss(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
```

`error.rs`:

```rust
/// A separation was refused before it became a job (the cap, `Busy`, no project, read-only).
#[error("{0}")]
Separation(SeparationError),
```

`lib.rs`:

```rust
pub mod separation_ports;
pub use separation_ports::{
    HELPER_PROTOCOL, MAX_SEPARATION_SECONDS, ModelInfo, ModelRef, ModelStatus, SeparatedStem,
    SeparationError, SeparationModels, SeparationRequest, StemKind, StemSeparator,
};
```

`fakes.rs` — two fakes with the ports' whole surface, because Task 13's tests drive the job through
them:

```rust
/// A separator that runs the closure a test gives it (writing the four files it reports)
/// and records whether it was asked. The closure form, not a fixed outcome, because the
/// real helper writes into `request.out_dir` and Task 13's job checks those paths.
pub struct FakeStemSeparator {
    calls: AtomicUsize,
    run: Box<dyn Fn(&SeparationRequest) -> Result<Vec<SeparatedStem>, SeparationError>
        + Send + Sync>,
    /// Runs inside `separate` before the closure: a test cancels the job's own token from
    /// here, which is the only way the runner sees a cancellation.
    during: Mutex<Option<Box<dyn FnOnce(&CancelToken) + Send>>>,
}

impl FakeStemSeparator {
    /// A separator that answers from `run`.
    pub fn new(run: impl Fn(&SeparationRequest) -> Result<Vec<SeparatedStem>, SeparationError>
        + Send + Sync + 'static) -> Self
    {
        Self { calls: AtomicUsize::new(0), run: Box::new(run), during: Mutex::new(None) }
    }
    pub fn calls(&self) -> usize { self.calls.load(Ordering::SeqCst) }
    pub fn during(&self, run: impl FnOnce(&CancelToken) + Send + 'static) {
        *self.during.lock().unwrap() = Some(Box::new(run));
    }
}

impl StemSeparator for FakeStemSeparator {
    fn separate(&self, request: &SeparationRequest, cancel: &CancelToken,
                progress: &mut dyn FnMut(f32), _status: &mut dyn FnMut(&str))
        -> Result<Vec<SeparatedStem>, SeparationError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(run) = self.during.lock().unwrap().take() { run(cancel); }
        progress(1.0);
        (self.run)(request)
    }
}

/// A store that answers from fields and records the consent it was asked with.
pub struct FakeSeparationModels {
    pub info: ModelInfo,
    /// `Mutex`/`Atomic`, not `Cell`/`RefCell`: the port is `Send + Sync`.
    status: Mutex<ModelStatus>,
    consent: AtomicBool,
    ensured: AtomicUsize,
    /// The `allow_download` of every `ensure` call.
    pub allowed: Mutex<Vec<bool>>,
    path: PathBuf,
}

impl FakeSeparationModels {
    pub fn ready(dir: &Path) -> Self { /* status Ready, consent true, path dir.join("w.safetensors"); the file need not exist */ }
    pub fn missing(dir: &Path) -> Self { /* status Missing, consent false */ }
    pub fn ensured(&self) -> usize { self.ensured.load(Ordering::SeqCst) }
}

impl SeparationModels for FakeSeparationModels { /* info/status/consent_given, and ensure records
    `allow_download` in `allowed`, bumps `ensured`, and returns `path` or ModelMissing */ }
```

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-application separation_ports`; expect PASS. Then `cargo xtask arch-check` (no new dependency) and `cargo test -p infamous-application` (the new `AppError` variant needs no match arm: it is not matched exhaustively anywhere).

- [ ] **Step 5: Commit**

```bash
git add crates/application/src
git commit -m "feat(application): separation ports, stem kinds and the user-facing errors"
```
