# Task 11 — `apps/separate`: demucs-core inference, warmup, WAVs

> Task 11 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 (the `demucs-core` inventory), 2 (the spike), 10 · **Can run in parallel with:**
> 9, 12 · **Shared files:** `apps/separate/*`

Spec section 4, the model half: decode the source once, re-check the cap on the **decoded** length,
load the safetensors, warm up, separate with chunk progress, and write four stereo WAVs at the source
rate. `demucs-core`'s names come from [`api-inventory.md`](api-inventory.md) and Task 2's spike — this
file is a sketch of the shape, the inventory is the truth.

**Warmup, decided:** every job is a new process, so the in-memory autotune is always cold. The helper
therefore runs `warmup()` on every run and emits the `warmup` phase line; spec §4's "only when the
autotune cache is empty" resolves to "every time" for a per-job process — record that in the report,
and if the inventory finds a **disk** autotune cache, gate on it instead (then the phase line is only
emitted on the slow first run). Consequence: the adapter's 15-minute watchdog applies to the first
line of every run, which is what Task 8 already does.

**Files:**
- Create: `apps/separate/src/{decode.rs,wav.rs}`
- Modify: `apps/separate/src/separate.rs` (Task 10's stub gains the real body), `Cargo.toml` (backend
  features, if Task 2's sketch is short)
- Create: `apps/separate/tests/smoke.rs`

**Interfaces:**
- `decode::decode(path, rate, max_seconds) -> Result<(Vec<f32>, Vec<f32>), Failure>` — native rate,
  mono duplicated
- `wav::write(path, rate, &[f32], &[f32]) -> std::io::Result<()>`
- `separate::run(&RunArgs, &Probe) -> Result<(), Failure>` — the whole inference
- `#[cfg(feature = "cpu")]` selects `NdArray<f32>`, otherwise `Wgpu`
- `impl Failure { pub fn line(code: &str, message: impl Into<String>) -> Self }` (Task 10's `error.rs`
  gains it here, with `numbers: None`)

- [ ] **Step 1: Write the failing tests**

`decode.rs` (in-process, generated WAVs):

```rust
#[test]
fn a_mono_file_is_duplicated_to_both_channels() {
    let (_dir, path) = wav(44_100, 1, 1);
    let (l, r) = decode::decode(&path, 44_100, 600.0).unwrap();
    assert_eq!(l.len(), 44_100);
    assert_eq!(l, r);
}

#[test]
fn a_stereo_file_keeps_both_channels() {
    let (_dir, path) = wav(48_000, 2, 1);   // left = +0.25, right = −0.25
    let (l, r) = decode::decode(&path, 48_000, 600.0).unwrap();
    assert!(l[0] > 0.0 && r[0] < 0.0);
}

#[test]
fn a_decoded_file_over_the_cap_is_refused() {
    let (_dir, path) = wav(44_100, 2, 2);
    assert!(matches!(decode::decode(&path, 44_100, 1.0), Err(Failure::Line { code, .. }) if code == "source-too-long"));
}
```

`tests/smoke.rs` — the opt-in real run:

```rust
#[test]
#[ignore = "needs the real weights: INFAMOUS_SEPARATION_WEIGHTS"]
fn four_stems_whose_sum_is_the_source() {
    // `#[ignore]`: running it at all is the opt-in, so a missing variable is a failure, not a skip.
    let weights = std::env::var("INFAMOUS_SEPARATION_WEIGHTS")
        .expect("set INFAMOUS_SEPARATION_WEIGHTS to the real htdemucs.safetensors");
    assert!(std::path::Path::new(&weights).is_file());
    // a 4 s synthetic mix (44.1 kHz, stereo) written to a temp wav
    let out = Command::new(env!("CARGO_BIN_EXE_infamous-separate"))
        .args(["--input", mix, "--out", out_dir, "--weights", &weights,
               "--model", "htdemucs", "--max-seconds", "10"])
        .output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // Read the four wavs: one per kind, each 44.1 kHz, stereo, the source's frame count.
    // Then assert the sum is close to the source: every sample within 0.05, and
    // `(sum - source).abs().max()` below 1.0 (no channel flip, no silence).
}
```

Run with `cargo test -p infamous-separate --features cpu -- --ignored four_stems`, or with the default
wgpu features and the real weights. Never in CI.

- [ ] **Step 2: Run the smoke test to see it fail** — with the weights set, the binary prints
  `internal: inference is not wired yet` (Task 10's stub) and exits 1:

```bash
INFAMOUS_SEPARATION_WEIGHTS=/tmp/opencode/htdemucs.safetensors \
  cargo test -p infamous-separate --features cpu -- --ignored four_stems --nocapture
```

- [ ] **Step 3: Implement**

`decode.rs` — symphonia's `SampleBuffer` loop (copy the pattern from `audio-files`), interleave to
two `Vec<f32>`; mono → `r = l.clone()`; re-check `frames / rate <= max_seconds` **after** decoding and
return `source-too-long` with the real numbers.

`separate.rs`:

```rust
#[cfg(feature = "cpu")]
type Backend = burn::backend::NdArray<f32>;
#[cfg(not(feature = "cpu"))]
type Backend = burn::backend::Wgpu;

pub fn run(args: &RunArgs, probe: &Probe) -> Result<(), Failure> {
    let (left, right) = decode::decode(&args.input, probe.rate, args.max_seconds)?;

    let bytes = std::fs::read(&args.weights)
        .map_err(|e| Failure::line("internal", format!("cannot read the weights: {e}")))?;
    let device = Default::default();
    let model = Demucs::<Backend>::from_bytes(ModelOptions::FourStem, &bytes, device)
        .map_err(|e| Failure::line("no-gpu", format!("the model could not start: {e}")))?;

    protocol::phase("warmup");
    model.warmup().map_err(|e| Failure::line("no-gpu", format!("warmup failed: {e}")))?;

    // The inventory's signature: the units (samples or seconds) are recorded there.
    let total = model.num_chunks(left.len() as u64).max(1);
    let mut done_chunks = 0u64;
    let listener = Listener { /* on_event: ChunkDone → done_chunks += 1; progress(done_chunks / total) */ };
    let stems = model.separate_with_listener(&left, &right, probe.rate, listener)
        .map_err(|e| Failure::line("internal", format!("separation failed: {e}")))?;

    let mut written = Vec::new();
    for stem in &stems {
        let kind = StemKind::parse(stem.id.as_str())
            .ok_or_else(|| Failure::line("internal", format!("unknown stem id {}", stem.id.as_str())))?;
        let path = args.out.join(format!("{}.wav", kind.as_str()));
        wav::write(&path, probe.rate, &stem.left, &stem.right)
            .map_err(|e| Failure::line("internal", format!("cannot write {}: {e}", path.display())))?;
        written.push((kind, path));
    }
    written.sort_by_key(|(kind, _)| *kind);
    protocol::done(&written);   // "drums", "bass", "vocals", "other"
    Ok(())
}
```

The listener implements whatever trait the inventory names (`ForwardListener`), with
`on_event(Event::ChunkStarted/ChunkDone/StemDone)` and `is_cancelled() -> false` (cancel is the
parent killing the group). Progress is **chunk-based**, so the bar moves on a long song.

`Cargo.toml`: the `cpu` feature also switches `burn`'s backend:
`cpu = ["demucs-core/ndarray", "burn/ndarray"]` (Task 2 already wrote it).

- [ ] **Step 4: Run it for real**

```bash
INFAMOUS_SEPARATION_WEIGHTS=/tmp/opencode/htdemucs.safetensors \
  cargo test -p infamous-separate --features cpu -- --ignored four_stems --nocapture
```

Expect PASS and four WAVs summing to the source. Then the wgpu path:

```bash
INFAMOUS_SEPARATION_WEIGHTS=/tmp/opencode/htdemucs.safetensors \
  cargo test -p infamous-separate -- --ignored four_stems --nocapture
```

Record both wall times in the report. Then `cargo test -p infamous-separate` (no weights) must still
pass in under a minute.

- [ ] **Step 5: Commit**

```bash
git add apps/separate
git commit -m "feat(separate): the helper runs htdemucs and writes the four stems"
```
