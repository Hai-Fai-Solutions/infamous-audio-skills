# Task 2 — **Gate**: the demucs-core spike

> Task 2 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 1 · **Can run in parallel with:** 6, 8 · **Shared files:** root `Cargo.toml`

The spike answers three questions with numbers, not opinions: does `demucs-core` build and run with
wgpu on this machine, what does a 30 s file cost in wall time and RAM, and do the four stems come
back at the **input** sample rate? If wgpu cannot initialise, **stop and report** — the release CPU
fallback is out of scope (S9).

**Files:**
- Create: `apps/separate/Cargo.toml`, `apps/separate/src/main.rs` (a spike mode; Tasks 10–11 turn it
  into the real CLI), `apps/separate/examples/spike.rs`, `.gitignore` entry for `apps/separate/target`
- Modify: root `Cargo.toml` (`members`, **not** `default-members`)
- Create: `docs/superpowers/spikes/2026-10-24-demucs.md`

- [ ] **Step 1: The crate**

```toml
[package]
name = "infamous-separate"
version = "0.1.0"
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish = false

[dependencies]
infamous-application = { workspace = true }
anyhow.workspace = true
hound.workspace = true
symphonia.workspace = true          # the workspace's audio-files feature list
serde_json.workspace = true
demucs-core = { git = "https://github.com/nikhilunni/demucs-rs", rev = "<Task 1's hash>" }
burn = { version = "0.20.1", features = ["wgpu", "autodiff"] }   # the features demucs-core needs

[features]
default = []
cpu = ["demucs-core/ndarray", "burn/ndarray"]
```

Add `"apps/separate"` to `[workspace] members`; **do not** add it to `default-members`. Run
`cargo metadata --no-deps | grep separate` to confirm, and `cargo build -p infamous-separate` — it
will take minutes and download Burn. If the build fails on a missing system dependency, record it in
the report (the spike stops).

- [ ] **Step 2: The spike program**

`apps/separate/examples/spike.rs`:

```rust
//! The Task 2 spike: 30 s of synthetic audio through the real weights, measured.

use std::time::Instant;

use demucs_core::{Demucs, ModelOptions};   // exact names: api-inventory.md

fn synthetic(rate: u32, seconds: usize) -> (Vec<f32>, Vec<f32>) {
    let n = rate as usize * seconds;
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut noise = 0.5f32; // deterministic LCG, no rand crate
    for i in 0..n {
        let t = i as f32 / rate as f32;
        noise = (noise * 1_103_515.245 + 12_345.0) % 1.0;
        let kick = ((t * 2.0).fract() * 60.0).sin() * 0.4;
        l[i] = (t * 220.0 * std::f32::consts::TAU).sin() * 0.3 + kick + (noise - 0.5) * 0.02;
        r[i] = (t * 330.0 * std::f32::consts::TAU).sin() * 0.3 + kick + (noise - 0.5) * 0.02;
    }
    (l, r)
}

fn rss_kb(key: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status").ok()
        .and_then(|s| s.lines().find(|l| l.starts_with(key)).map(str::to_owned))
        .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        .unwrap_or(0)
}

fn main() -> anyhow::Result<()> {
    let weights = std::env::var("INFAMOUS_SEPARATION_WEIGHTS")?;
    let rate = 44_100u32;
    let (l, r) = synthetic(rate, 30);

    let bytes = std::fs::read(&weights)?;
    let t = Instant::now();
    let model = Demucs::from_bytes(ModelOptions::FourStem, &bytes, Default::default())?;
    let load = t.elapsed();

    let t = Instant::now();
    model.warmup()?;
    let warmup = t.elapsed();

    let t = Instant::now();
    let stems = model.separate(&l, &r, rate)?;   // or separate_with_listener, see the inventory
    let run = t.elapsed();

    for s in &stems {
        println!("{}: {} frames @ {} Hz, peek {:.3}", s.id.as_str(), s.left.len(), rate,
                 s.left.iter().chain(s.right.iter()).fold(0.0f32, |m, v| m.max(v.abs())));
    }
    println!("load {:?} warmup {:?} separate {:?} peak_rss_kb {}", load, warmup, run, rss_kb("VmHWM"));
    Ok(())
}
```

Use the inventory's real method names and return types (the listener form if `separate` is absent).

- [ ] **Step 3: Run it on the real weights**

```bash
INFAMOUS_SEPARATION_WEIGHTS=/tmp/opencode/htdemucs.safetensors \
  cargo run -p infamous-separate --release --example spike 2>&1 | tee /tmp/opencode/spike.log
```

Expected: four stems named `drums`, `bass`, `other`, `vocals`, each `1 323 000` frames (30 s × 44.1
kHz) — **confirm the rate is the input rate**, not 44.1 kHz by coincidence. Record: load, warmup,
separate wall times, peak RSS, GPU name, and whether the stems look plausible (non-silent, sum ≈
input). If the process panics on adapter creation or produces silence, **stop and report**.

- [ ] **Step 4: The report**

Write `docs/superpowers/spikes/2026-10-24-demucs.md`: machine (GPU, RAM, OS, driver), the versions
(demucs-core commit, burn, wgpu), the timings, the peak RSS, the native-rate finding, and the
verdict (`go` / `stop`). If `go`, note the per-minute cost so Task 11's smoke test can set a timeout.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml apps/separate docs/superpowers/spikes/2026-10-24-demucs.md
git commit -m "feat(separate): task 2 — demucs-core spike on the real weights"
```
