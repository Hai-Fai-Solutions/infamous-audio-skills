# Task 10 — `apps/separate`: CLI, probe, cap, protocol, `--version`

> Task 10 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 2 · **Can run in parallel with:** 7, 9 · **Shared files:** `apps/separate/*`

Spec section 4, everything **before** the model loads: the argument surface, the probe (format,
channels, duration — refused before decoding), the protocol emitter and `--version`. The spike's
`main.rs` becomes a real structure. No weights are read by this task's tests.

**Files:**
- Create: `apps/separate/src/{args.rs,probe.rs,protocol.rs,wav.rs}`
- Modify: `apps/separate/src/main.rs`, `apps/separate/Cargo.toml` (if a dep is missing)
- Create: `apps/separate/tests/cli.rs`

**Interfaces:**
- `args::Args { input: PathBuf, out: PathBuf, weights: PathBuf, model: String, max_seconds: f64 }`; `Args::parse(iter) -> Result<Args, Usage>`
- `probe::probe(path) -> Result<Probe, ProbeError>`; `Probe { rate: u32, channels: usize, seconds: f64 }`
- `protocol::{phase, progress, done, error}` — each writes one line and flushes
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
    assert_eq!(Args::parse(["--version"]).unwrap(), Args::Version);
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
    let (_, path) = wav(44_100, 2, 2);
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
    // generate a 2 s wav, run with --max-seconds 1, assert one {"event":"error","code":"source-too-long"} line,
    // the limit/actual fields, and a non-zero exit; assert the out dir stayed empty.
}

#[test]
fn a_missing_flag_exits_two_with_usage_on_stderr() { … }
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

`protocol.rs`:

```rust
pub fn phase(name: &str) { println!("{}", json!({"event": "phase", "phase": name})); let _ = std::io::stdout().flush(); }
pub fn progress(fraction: f32) { … }   // only when it moved by ≥ 0.5 % since the last call
pub fn done(stems: &[(StemKind, PathBuf)]) { … }
pub fn error(code: &str, message: &str) { … }   // + the optional limit/actual for source-too-long
```

`main.rs`:

```rust
fn main() {
    match run() {
        Ok(()) => {}
        Err(Failure::Usage(text)) => { eprintln!("{text}"); std::process::exit(2); }
        Err(Failure::Line { code, message, limit, actual }) => {
            protocol::error_with(code, &message, limit, actual);
            std::process::exit(1);
        }
    }
}
```

`run()` for this task: parse → `if Version { print the version JSON; return Ok(()) }` → probe with
`args.max_seconds` → `todo!()` **is forbidden**: leave the refusal path and then return
`Failure::Line { code: "internal", message: "inference is not wired yet".into() }`? No — Task 11
replaces this, and Task 10 must ship a coherent binary. Implement `run()` up to the probe and then
call `separate::run(&args, &probe)` from a stub module that returns the `internal` failure; Task 11
fills it. The stub is a `todo!`-free function with a real error line, and the smoke test of Task 11
replaces it. State in the report that `internal: inference is not wired yet` is expected until Task 11.

`wav.rs` — `pub fn write(path, rate, left, right) -> io::Result<()>` with `hound`, f32, 2 channels,
using the same temp-then-rename discipline as the audio adapter.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-separate`; expect PASS. `cargo test -p
  infamous-separate --features cpu` must still compile (it does not touch inference in this task).

- [ ] **Step 5: Commit**

```bash
git add apps/separate
git commit -m "feat(separate): the helper's CLI, probe, cap and protocol"
```
