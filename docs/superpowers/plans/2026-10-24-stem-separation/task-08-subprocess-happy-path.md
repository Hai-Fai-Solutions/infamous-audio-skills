# Task 8 — `adapters/separation`: spawn, protocol, `--version`, happy path

> Task 8 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3 · **Can run in parallel with:** 7, 10 · **Shared files:** `crates/adapters/separation/Cargo.toml`

Spec sections 3 and 4. The child process half: its own process group, a lazily probed protocol
version, a one-at-a-time slot, a stdout reader that cannot be flooded into memory, an `out_dir`
containment check, and the happy path. **Every failure mapping is Task 9** — here an `error` line is
simply a failed helper.

**Files:**
- Create: `crates/adapters/separation/src/protocol.rs`, `src/helper.rs`
- Modify: `crates/adapters/separation/src/lib.rs`; `Cargo.toml` (the unix target gains `rustix`)

**Interfaces:**
- `pub struct SubprocessSeparator { … }`; `new(program: PathBuf) -> Self` (**infallible**)
- `SubprocessSeparator::with_limits(program, limits)`; `pub struct Limits { … }` with `Default` and
  `Limits::fast()` for tests
- `impl StemSeparator for SubprocessSeparator`
- `protocol::Line` — the serde enum of the four JSON lines

- [ ] **Step 1: Write the failing test with a fake helper**

`helper.rs`'s test module, `#[cfg(unix)]` (start it with
`#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]`):

```rust
fn script(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-separate.sh");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

const VERSION: &str = r#"if [ "$1" = "--version" ]; then echo '{"version":"0.1.0","protocol":1}'; exit 0; fi"#;

fn done_line(out: &str) -> String {
    format!(r#"echo '{{"event":"done","stems":[{{"kind":"drums","path":"{out}/drums.wav"}},{{"kind":"bass","path":"{out}/bass.wav"}},{{"kind":"vocals","path":"{out}/vocals.wav"}},{{"kind":"other","path":"{out}/other.wav"}}]}}'"#)
}

#[test]
fn the_happy_path_returns_the_four_stems_in_kind_order() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let program = script(dir.path(), &format!(
        "{VERSION}
out=\"$4\"
echo '{{\"event\":\"phase\",\"phase\":\"warmup\"}}'
echo '{{\"event\":\"progress\",\"fraction\":0.5}}'
for k in drums bass vocals other; do : > \"$out/$k.wav\"; done
{}", done_line(&out.display().to_string())));
    let separator = SubprocessSeparator::with_limits(program, Limits::fast());
    let request = SeparationRequest { source: dir.path().join("mix.wav"), out_dir: out, weights: dir.path().join("w.wav"), model: ModelRef { id: "htdemucs".into() }, max_seconds: 600.0 };
    let mut phases = Vec::new();
    let mut last = 0.0;
    let stems = separator.separate(&request, &CancelToken::new(),
        &mut |f| last = f, &mut |s| phases.push(s.to_owned())).unwrap();
    assert_eq!(stems.iter().map(|s| s.kind).collect::<Vec<_>>(), StemKind::ALL);
    assert_eq!(last, 1.0, "done implies 100 %");
    assert!(phases.iter().any(|p| p.contains("Preparing GPU")), "{phases:?}");
    for kind in StemKind::ALL {
        assert!(request.out_dir.join(format!("{}.wav", kind.as_str())).is_file(),
                "the adapter must not accept a done line whose files are not there");
    }
}
```

The fake's `$4` is `--out`'s value (the adapter passes `--input <src> --out <dir> --weights <file>
--model <id> --max-seconds <n>`). A second test pins that order:

```rust
#[test]
fn the_helper_gets_the_agreed_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let argv = dir.path().join("argv.txt");
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let program = script(dir.path(), &format!("printf '%s\\n' \"$@\" > {}", argv.display()));
    let separator = SubprocessSeparator::with_limits(program, Limits::fast());
    let request = request_for(&dir, &out);
    let _ = separator.separate(&request, &CancelToken::new(), &mut |_| {}, &mut |_| {});
    let seen: Vec<String> = std::fs::read_to_string(&argv).unwrap().lines().map(str::to_owned).collect();
    assert_eq!(seen, [
        "--input", request.source.to_str().unwrap(),
        "--out", out.to_str().unwrap(),
        "--weights", request.weights.to_str().unwrap(),
        "--model", "htdemucs",
        "--max-seconds", "600",
    ]);
}
```

- [ ] **Step 2: Run it to see it fail** — `cargo test -p infamous-adapter-separation the_happy_path`; FAIL to compile.

- [ ] **Step 3: Implement**

`protocol.rs`:

```rust
//! The helper's JSON-lines protocol (spec section 4).

use std::path::PathBuf;

/// One line on the helper's stdout.
#[derive(Debug, serde::Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
pub enum Line {
    /// A long phase began (`warmup`).
    Phase { phase: String },
    /// How far the separation is, 0…1.
    Progress { fraction: f32 },
    /// The four stems, written.
    Done { stems: Vec<DoneStem> },
    /// A typed failure (Task 9 maps the code).
    Error { code: String, message: String, limit: Option<u64>, actual: Option<u64> },
    /// A line this protocol version does not know: ignored, not a failure (spec section 4).
    #[serde(other)]
    Unknown,
}

/// One stem in a `done` line.
#[derive(Debug, serde::Deserialize)]
pub struct DoneStem { pub kind: String, pub path: PathBuf }
```

`helper.rs`:

```rust
/// The adapter's own limits: two watchdogs and three caps.
pub struct Limits {
    /// No line at all for this long → the helper is stuck.
    pub progress: Duration,
    /// … but after a `warmup` phase line, this long (first-run autotune).
    pub warmup: Duration,
    /// The whole of stdout (all stems' progress) may not exceed this.
    pub stdout: usize,
    /// One line may not exceed this.
    pub line: usize,
    /// The tail of stderr kept for the error message.
    pub stderr: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { progress: Duration::from_secs(300), warmup: Duration::from_secs(900),
               stdout: 1 << 20, line: 64 << 10, stderr: 1 << 20 }
    }
}

impl Limits { pub fn fast() -> Self { Self { progress: Duration::from_millis(300), warmup: Duration::from_millis(600), ..Self::default() } } }

pub struct SubprocessSeparator {
    program: PathBuf,
    limits: Limits,
    /// One separation at a time (S11). `try_lock` makes the second one `Busy`, not queued.
    slot: Mutex<()>,
    /// The probed protocol version, once.
    protocol: Mutex<Option<u32>>,
}

impl SubprocessSeparator {
    pub fn new(program: PathBuf) -> Self { Self::with_limits(program, Limits::default()) }
    pub fn with_limits(program: PathBuf, limits: Limits) -> Self { … }

    /// Runs `--version` once; `HelperMissing` if it cannot start, `HelperOutdated` on a mismatch.
    fn protocol(&self) -> Result<u32, SeparationError> { … unlock, spawn, read one line, parse … }
}

impl StemSeparator for SubprocessSeparator {
    fn separate(&self, request: &SeparationRequest, cancel: &CancelToken,
                progress: &mut dyn FnMut(f32), status: &mut dyn FnMut(&str))
        -> Result<Vec<SeparatedStem>, SeparationError> {
        let _slot = self.slot.try_lock().map_err(|_| SeparationError::Busy)?;
        self.protocol()?;
        let mut command = Command::new(&self.program);
        command
            .args(["--input"]).arg(&request.source)
            .args(["--out"]).arg(&request.out_dir)
            .args(["--weights"]).arg(&request.weights)
            .args(["--model", &request.model.id])
            .args(["--max-seconds"]).arg(format!("{}", request.max_seconds))
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn().map_err(|_| SeparationError::HelperMissing)?;

        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            kill_group(&mut child);
            return Err(SeparationError::Protocol { message: "the helper has no pipes".into() });
        };
        let drained = Arc::new(Mutex::new(Vec::new()));
        spawn_stderr_drain(stderr, Arc::clone(&drained));

        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() { break; }
            }
        });

        let mut bytes = 0usize;
        let mut last = Instant::now();
        let mut warmup = false;
        let mut done: Option<Vec<DoneStem>> = None;
        loop {
            if cancel.is_cancelled() { kill_group(&mut child); return Err(SeparationError::Cancelled); }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => {
                    last = Instant::now();
                    bytes += line.len();
                    if bytes > self.limits.stdout || line.len() > self.limits.line {
                        kill_group(&mut child);
                        return Err(SeparationError::Protocol { message: "stdout limit".into() });
                    }
                    match serde_json::from_str::<Line>(&line) {
                        Ok(Line::Phase { phase }) => {
                            if phase == "warmup" { warmup = true; status("Preparing GPU"); }
                        }
                        Ok(Line::Progress { fraction }) => progress(fraction.clamp(0.0, 1.0)),
                        Ok(Line::Done { stems }) => { done = Some(stems); break; }
                        Ok(Line::Error { message, .. }) => {   // Task 9 maps the code
                            kill_group(&mut child);
                            return Err(SeparationError::HelperFailed { message });
                        }
                        Ok(Line::Unknown) => {}
                        Err(_) => {
                            kill_group(&mut child);
                            return Err(SeparationError::Protocol {
                                message: "a line is not a protocol object".into() });
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let limit = if warmup { self.limits.warmup } else { self.limits.progress };
                    if last.elapsed() > limit {
                        kill_group(&mut child);
                        return Err(SeparationError::HelperUnresponsive);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if let Some(stems) = done {
            // `done` ends the stream: nothing the helper forked may outlive it, and a helper
            // that prints `done` and then hangs must not freeze the job (the group kill reaps it).
            kill_group(&mut child);
            return validate(stems, &request.out_dir, progress);
        }
        let status = child.wait()
            .map_err(|error| SeparationError::Protocol { message: error.to_string() })?;
        if !status.success() {
            return Err(SeparationError::HelperCrashed {
                exit: status.code(), signal: None, stderr: tail(&drained),
            });
        }
        Err(SeparationError::Protocol { message: "the helper exited without done".into() })
    }
}

/// Every reported path must be exactly `out_dir/<kind>.wav`, exist, and be the four kinds.
fn validate(stems: Vec<DoneStem>, out_dir: &Path, progress: &mut dyn FnMut(f32))
    -> Result<Vec<SeparatedStem>, SeparationError> {
    let mut got = Vec::new();
    for stem in stems {
        let kind = StemKind::parse(&stem.kind).ok_or_else(|| SeparationError::Protocol {
            message: format!("unknown kind {}", stem.kind) })?;
        let expected = out_dir.join(format!("{}.wav", kind.as_str()));
        if stem.path != expected || !stem.path.is_file() {
            return Err(SeparationError::Protocol {
                message: "a stem is missing or outside the output folder".into() });
        }
        got.push(SeparatedStem { kind, path: stem.path });
    }
    got.sort_by_key(|s| s.kind);
    if got.len() != 4 || got.iter().map(|s| s.kind).ne(StemKind::ALL) {
        return Err(SeparationError::Protocol {
            message: "the helper did not return the four stems".into() });
    }
    progress(1.0);
    Ok(got)
}

/// Drains the child's stderr into a buffer, so a chatty helper never blocks on a full pipe
/// and a crash still says why. Task 9 caps it at `Limits::stderr`.
fn spawn_stderr_drain(mut stderr: ChildStderr, into: Arc<Mutex<Vec<u8>>>) {
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = [0u8; 8192];
        loop {
            match stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => { if let Ok(mut into) = into.lock() { into.extend_from_slice(&buf[..n]); } }
            }
        }
    });
}

/// The tail of the drained stderr, for the crash message.
fn tail(drained: &Arc<Mutex<Vec<u8>>>) -> String {
    drained.lock().map(|text| String::from_utf8_lossy(&text).into_owned()).unwrap_or_default()
}

/// SIGKILL to the helper's whole process group, then reap.
///
/// The same **safe** call the plugin scanner uses (`process_scanner.rs`, `rustix`): the crate
/// forbids `unsafe`, so `libc::kill` is not an option. The group id is the child's own pid,
/// which `process_group(0)` made it.
fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = i32::try_from(child.id()).ok().and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}
```

`Cargo.toml`:

```toml
[target.'cfg(unix)'.dependencies]
rustix = { workspace = true, features = ["process"] }
```

Task 9 adds the stderr cap and maps the `error` codes; Task 8's two deadlines and group kill are
already the ones review focus 5 needs.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-separation`; expect PASS. Run the suite twice to catch a flaky port/thread test.

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/separation
git commit -m "feat(separation): the helper subprocess — spawn, protocol, version, happy path"
```
