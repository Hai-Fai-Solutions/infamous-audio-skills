# Task 8 — `adapters/separation`: spawn, protocol, `--version`, happy path

> Task 8 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3 · **Can run in parallel with:** 7, 10 · **Shared files:** none

Spec sections 3 and 4. The child process half: its own process group, a lazily probed protocol
version, a one-at-a-time slot, a stdout reader that cannot be flooded into memory, an `out_dir`
containment check, and the happy path. **Every failure mapping is Task 9** — here an `error` line is
simply a failed helper.

**Files:**
- Create: `crates/adapters/separation/src/protocol.rs`, `src/helper.rs`
- Modify: `crates/adapters/separation/src/lib.rs`; `Cargo.toml` (`libc` on unix)

**Interfaces:**
- `pub struct SubprocessSeparator { … }`; `new(program: PathBuf) -> Self` (**infallible**)
- `SubprocessSeparator::with_limits(program, limits)`; `pub struct Limits { … }` with `Default` and
  `Limits::fast()` for tests
- `impl StemSeparator for SubprocessSeparator`
- `protocol::Line` — the serde enum of the four JSON lines

- [ ] **Step 1: Write the failing test with a fake helper**

`helper.rs`'s test module, `#[cfg(unix)]`:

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
out=\"$6\"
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
}
```

Argument positions in the fake (`$6`) depend on the real CLI order — assert the args the adapter
passes in a second test instead of guessing:

```rust
#[test]
fn the_helper_gets_the_agreed_arguments() {
    // a script that echoes its argv into a file; assert the six flags of spec section 4, in order.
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
    Phase { phase: String },
    Progress { fraction: f32 },
    Done { stems: Vec<DoneStem> },
    Error { code: String, message: String, limit: Option<u64>, actual: Option<u64> },
}

/// One stem in a `done` line.
#[derive(Debug, serde::Deserialize)]
pub struct DoneStem { pub kind: String, pub path: PathBuf }
```

`helper.rs`:

```rust
pub struct Limits {
    /// No `progress` line for this long → the helper is stuck.
    pub progress: Duration,
    /// … but after a `warmup` phase line, this long (first-run autotune).
    pub warmup: Duration,
    pub stdout: usize,
    pub line: usize,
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
        let mut child = Command::new(&self.program)
            .args(["--input"]).arg(&request.source)
            .args(["--out"]).arg(&request.out_dir)
            .args(["--weights"]).arg(&request.weights)
            .args(["--model", &request.model.id])
            .args(["--max-seconds"]).arg(format!("{}", request.max_seconds))
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|_| SeparationError::HelperMissing)?;

        let stderr = child.stderr.take().unwrap();
        let drained = Arc::new(Mutex::new(Vec::new()));   // Task 9 caps it
        spawn_stderr_drain(stderr, Arc::clone(&drained));

        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() { break; }
            }
        });

        let mut bytes = 0usize;
        let mut warmup = false;
        let mut done: Option<Vec<DoneStem>> = None;
        loop {
            if cancel.is_cancelled() { kill_group(&mut child); return Err(SeparationError::Cancelled); }
            match rx.recv_timeout(self.limits.progress.min(Duration::from_millis(100))) {
                Ok(line) => {
                    bytes += line.len();
                    if bytes > self.limits.stdout || line.len() > self.limits.line {
                        kill_group(&mut child);
                        return Err(SeparationError::Protocol { message: "stdout limit".into() });
                    }
                    match serde_json::from_str::<Line>(&line) {
                        Ok(Line::Phase { phase }) => { warmup |= phase == "warmup"; if warmup { status("Preparing GPU (first run)"); } }
                        Ok(Line::Progress { fraction }) => progress(fraction.clamp(0.0, 1.0)),
                        Ok(Line::Done { stems }) => { done = Some(stems); break; }
                        Ok(Line::Error { message, .. }) => {   // Task 9 maps the codes
                            kill_group(&mut child);
                            return Err(SeparationError::HelperFailed { message });
                        }
                        Err(_) => { kill_group(&mut child); return Err(SeparationError::Protocol { message: "a line is not a protocol object".into() }); }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let limit = if warmup { self.limits.warmup } else { self.limits.progress };
                    // Task 9 tracks the last progress time; Task 8's single deadline is the fast path.
                    if /* elapsed since the last line */ > limit { kill_group(&mut child); return Err(SeparationError::HelperUnresponsive); }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let status = child.wait().map_err(|error| SeparationError::Protocol { message: error.to_string() })?;
        if !status.success() { return Err(SeparationError::HelperCrashed { exit: status.code(), signal: None, stderr: tail(&drained) }); }
        let stems = done.ok_or(SeparationError::Protocol { message: "the helper exited without done".into() })?;
        validate(stems, &request.out_dir, progress)
    }
}

/// Every reported path must be exactly `out_dir/<kind>.wav`, and the set the four kinds.
fn validate(stems: Vec<DoneStem>, out_dir: &Path, progress: &mut dyn FnMut(f32)) -> Result<Vec<SeparatedStem>, SeparationError> {
    let mut got = Vec::new();
    for stem in stems {
        let kind = StemKind::parse(&stem.kind).ok_or_else(|| SeparationError::Protocol { message: format!("unknown kind {}", stem.kind) })?;
        let expected = out_dir.join(format!("{}.wav", kind.as_str()));
        if stem.path != expected {
            return Err(SeparationError::Protocol { message: "a stem is outside the output folder".into() });
        }
        got.push(SeparatedStem { kind, path: stem.path });
    }
    got.sort_by_key(|s| s.kind);
    if got.len() != 4 || got.iter().map(|s| s.kind).ne(StemKind::ALL) {
        return Err(SeparationError::Protocol { message: "the helper did not return the four stems".into() });
    }
    progress(1.0);
    Ok(got)
}

/// SIGKILL to the whole group, then reap. Copied from `process_scanner.rs` (~15 lines).
fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL); }
    let _ = child.kill();
    let _ = child.wait();
}
```

`spawn_stderr_drain` reads to a capped `Vec` and logs it on failure. The elapsed-time bookkeeping
(the commented line) becomes an `Instant` updated on every line; that is enough for Task 8, and Task
9 replaces the single deadline with the two of `Limits`.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-separation`; expect PASS. Run the suite twice to catch a flaky port/thread test.

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/separation
git commit -m "feat(separation): the helper subprocess — spawn, protocol, version, happy path"
```
