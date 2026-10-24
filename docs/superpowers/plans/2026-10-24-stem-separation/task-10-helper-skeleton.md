# Task 10 — `apps/separate`: CLI, probe, cap, protocol, `--version`

> Task 10 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 2 · **Can run in parallel with:** 7, 8 · **Shared files:** `apps/separate/*`

Spec section 4, everything **before** the model loads: the argument surface, the probe (format,
channels, duration — refused before decoding), the protocol emitter and `--version`. The spike's
`main.rs` becomes a real structure. No weights are read by this task's tests.

**Files:**
- Create: `apps/separate/src/{args.rs,error.rs,probe.rs,protocol.rs,separate.rs}`
  (`wav.rs` arrives with Task 11, which first writes a file; an unused module would fail `-D warnings`)
- Modify: `apps/separate/src/main.rs`, `apps/separate/Cargo.toml` (if a dep is missing)
- Create: `apps/separate/tests/cli.rs`

**Interfaces:**
- `args::{Args, RunArgs}`; `Args::parse(iter) -> Result<Args, Usage>`; `enum Args { Version, Run(RunArgs) }`
- `RunArgs { input: PathBuf, out: PathBuf, weights: PathBuf, model: String, max_seconds: f64 }`
- `error::Failure { Usage(String), Line { code: String, message: String, numbers: Option<(u64, u64)> } }`
- `probe::probe(path) -> Result<Probe, ProbeError>`; `probe::probe_with_cap(path, cap) -> Result<Probe, ProbeError>`
- `Probe { rate: u32, channels: usize, seconds: f64 }`
- `protocol::{version, phase, progress, done, error}` — each writes one JSON line and flushes
- `separate::run(&RunArgs, &Probe) -> Result<(), Failure>` — the stub this task ships
- Exit codes: `0` only after `done`, `1` after an `error` line, `2` for usage

- [ ] **Step 1: Write the failing tests**

`args.rs`, in-process:

```rust
#[test]
fn the_flags_of_the_spec_parse() {
    let a = Args::parse(["--input", "in.wav", "--out", "o", "--weights", "w", "--model", "htdemucs", "--max-seconds", "600"]).unwrap();
    assert_eq!(a.max_seconds, 600.0);
}

#[test]
fn a_missing_flag_is_a_usage_error() {
    assert!(Args::parse(["--input", "in.wav"]).is_err());
}

#[test]
fn version_is_recognised_without_the_other_flags() {
    assert!(matches!(Args::parse(["--version"]).unwrap(), Args::Version));
}

#[test]
fn the_cap_defaults_when_the_flag_is_absent() {
    let a = Args::parse(["--input", "in.wav", "--out", "o", "--weights", "w", "--model", "htdemucs"]).unwrap();
    let Args::Run(run) = a else { panic!("expected a run") };
    assert_eq!(run.max_seconds, MAX_SEPARATION_SECONDS);
}
```

`probe.rs`, on a generated WAV (write it with `hound`):

```rust
#[test]
fn a_stereo_wav_probes_its_rate_and_duration() {
    let (dir, path) = wav(48_000, 2, 2);   // 2 s
    let p = probe::probe(&path).unwrap();
    assert_eq!((p.rate, p.channels), (48_000, 2));
    assert!((p.seconds - 2.0).abs() < 0.01);
}

#[test]
fn mono_is_accepted_and_more_than_two_channels_is_refused() {
    assert_eq!(probe::probe(&wav(44_100, 1, 1).1).unwrap().channels, 1);
    assert!(matches!(probe::probe(&wav(44_100, 3, 1).1), Err(ProbeError::Channels(3))));
}

#[test]
fn an_over_cap_file_is_refused_before_decoding() {
    let (_dir, path) = wav(44_100, 2, 2);   // keep the temp dir alive: dropping it deletes the file
    assert!(matches!(probe::probe_with_cap(&path, 1.0), Err(ProbeError::TooLong { .. })));
}

#[test]
fn a_non_audio_file_is_a_bad_input() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.wav");
    std::fs::write(&path, b"not audio").unwrap();
    assert!(matches!(probe::probe(&path), Err(ProbeError::Unreadable(_))));
}
```

`tests/cli.rs`, the binary (`#[cfg(unix)]` not needed — it is portable):

```rust
#[test]
fn version_prints_the_protocol_and_exits_zero() {
    let out = Command::new(env!("CARGO_BIN_EXE_infamous-separate")).arg("--version").output().unwrap();
    assert!(out.status.success());
    let line: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(line["protocol"], HELPER_PROTOCOL);
    assert!(line["version"].is_string());
}

#[test]
fn an_over_cap_source_prints_an_error_line_and_exits_one() {
    let dir = tempfile::tempdir().unwrap();
    let (wav_dir, wav) = write_stereo(dir.path(), 44_100, 2);
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_infamous-separate"))
        .args(["--input"]).arg(&wav)
        .args(["--out"]).arg(&out)
        .args(["--weights"]).arg(dir.path().join("w.safetensors"))
        .args(["--model", "htdemucs", "--max-seconds", "1"])
        .output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let line: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(line["event"], "error");
    assert_eq!(line["code"], "source-too-long");
    assert_eq!(line["limit"], 1);
    assert_eq!(line["actual"], 2);
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0, "nothing was written");
    drop(wav_dir);
}

#[test]
fn a_missing_flag_exits_two_with_usage_on_stderr() {
    let out = Command::new(env!("CARGO_BIN_EXE_infamous-separate")).arg("--input").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--out"));
    assert!(out.stdout.is_empty(), "usage never writes the protocol stream");
}

#[test]
fn the_four_kinds_are_the_protocol_names() {
    // `protocol::done` writes these; the adapter parses them back.
    let names: Vec<&str> = StemKind::ALL.iter().map(StemKind::as_str).collect();
    assert_eq!(names, ["drums", "bass", "vocals", "other"]);
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-separate`; FAIL to compile.

- [ ] **Step 3: Implement**

`args.rs` — no clap: a 40-line iterator parser with the six flags and `--version`. `--max-seconds`
defaults to `MAX_SEPARATION_SECONDS` when absent (and is always passed by the adapter).

`probe.rs` — use the **same** symphonia setup as `crates/adapters/audio-files` (the inventory has the
feature list and the probe pattern): `symphonia::default::get_probe().format(...)`, read the tracks,
take the first audio track's `sample_rate`, `channels.count()`, and the duration from
`n_frames / rate` (fall back to the format's `time_base` when `n_frames` is absent). Rules:

```rust
pub enum ProbeError {
    Unreadable(String),          // code "bad-input"
    Channels(usize),             // "bad-input": "this file has N channels; stereo or mono is supported"
    Empty,                       // "bad-input"
    TooLong { limit_s: u64, actual_s: u64 },   // "source-too-long"
}
```

`protocol.rs` — stdout **is** the protocol, so the module carries the crate's one
`#![allow(clippy::print_stdout)]` with a doc comment saying why (the same reasoning as
`apps/cli/src/main.rs:4`); nothing else in the helper prints to stdout, and the `mcp`-style
argument applies: a stray line would corrupt a stem.

```rust
/// A long phase began. stdout is the protocol stream; nothing else may write there.
pub fn phase(name: &str) { write_line(&serde_json::json!({"event": "phase", "phase": name})); }
/// How far it is, 0…1 — emitted only when it moved by at least half a percent.
pub fn progress(fraction: f32) { /* compare with the last sent value */ }
/// The four stems, written.
pub fn done(stems: &[(StemKind, PathBuf)]) {
    let stems: Vec<_> = stems.iter()
        .map(|(kind, path)| serde_json::json!({"kind": kind.as_str(), "path": path}))
        .collect();
    write_line(&serde_json::json!({"event": "done", "stems": stems}));
}
/// A typed failure; `numbers` is the cap and the actual length for `source-too-long`.
pub fn error(code: &str, message: &str, numbers: Option<(u64, u64)>) {
    let mut line = serde_json::json!({"event": "error", "code": code, "message": message});
    if let Some((limit, actual)) = numbers {
        line["limit"] = limit.into();
        line["actual"] = actual.into();
    }
    write_line(&line);
}

fn write_line(line: &serde_json::Value) {
    println!("{line}");
    let _ = std::io::stdout().flush();
}
```

`error.rs`:

```rust
/// Why the helper is exiting without a `done` line.
pub enum Failure {
    /// Wrong arguments: stderr and exit 2.
    Usage(String),
    /// One `error` line and exit 1.
    Line { code: String, message: String, numbers: Option<(u64, u64)> },
}
```

`main.rs`:

```rust
fn main() {
    match run() {
        Ok(()) => {}
        Err(Failure::Usage(text)) => {
            eprintln!("{text}");
            std::process::exit(2);
        }
        Err(Failure::Line { code, message, numbers }) => {
            protocol::error(&code, &message, numbers);
            std::process::exit(1);
        }
    }
}

fn run() -> Result<(), Failure> {
    let args = Args::parse(std::env::args_os().skip(1))?;
    let Args::Run(run) = args else {
        protocol::version();          // {"version": env!("CARGO_PKG_VERSION"), "protocol": HELP}
        return Ok(());
    };
    let probe = probe::probe_with_cap(&run.input, run.max_seconds)?;
    separate::run(&run, &probe)        // Task 11 replaces the stub's body
}
```

`separate.rs`, this task's stub — coherent, `todo!`-free, and replaced by Task 11:

```rust
/// The inference half. Until Task 11 this refuses with a real protocol line instead of pretending.
pub fn run(_args: &RunArgs, _probe: &Probe) -> Result<(), Failure> {
    Err(Failure::Line {
        code: "internal".into(),
        message: "inference is not wired yet".into(),
        numbers: None,
    })
}
```

`FAILURE` conversions: `impl From<Usage> for Failure` and `impl From<ProbeError> for Failure`, so
`run()` above stays one line per step. `ProbeError` maps to `bad-input` (with the channel message)
or `source-too-long` (its `limit_s`/`actual_s`).

`wav.rs` is **not** in this task: nothing writes audio until Task 11, and an unused `pub` module in a
binary crate is a `dead_code` warning under `-D warnings`.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-separate`; expect PASS. `cargo test -p
  infamous-separate --features cpu` must still compile. Then `cargo clippy -p infamous-separate
  --all-targets -- -D warnings` (the `print_stdout` allowance is scoped to `protocol.rs`; the lint
  is a real check here, not a switch-off).

- [ ] **Step 5: Commit**

```bash
git add apps/separate
git commit -m "feat(separate): the helper's CLI, probe, cap and protocol"
```
