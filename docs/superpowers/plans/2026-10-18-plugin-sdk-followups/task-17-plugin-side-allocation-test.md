# Task 17 — I4: prove the compressor's own audio code allocates nothing

> Task 17 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** everything except Task 18 (it also edits `plugins/compressor/src/plugin.rs`: run 17 first) · **Shared files (append conflicts possible):** `plugins/compressor/src/plugin.rs`, `plugins/compressor/Cargo.toml`, `crates/adapters/engine/tests/clap_realtime.rs`
> **Gates sub-project 4:** no

**The gap (review I4).** `tests/clap_realtime.rs` makes `assert_no_alloc::AllocDisabler` the test binary's
global allocator and calls `ClapEffect::process` inside `assert_no_alloc`. The plugins are separate `cdylib`s
loaded with `dlopen`; each has its own copy of the Rust standard library and its own allocator, which the
host test's allocator never sees. So those tests prove the **host wrapper** allocates nothing and say nothing
about `InfamousCompressor::process` — the code that actually runs the DSP on the audio thread.

**The fix.**
1. Make the plugin's block work testable without a host: `InfamousCompressor::run(&mut self, &mut [&mut [f32]])`
   holds everything `process` does after unwrapping nice-plug's `Buffer`; `process` becomes
   `self.run(buffer.as_slice())`, and the DSP set-up of `activate` moves into `start(rate)`. No behaviour changes.
2. A unit test in the plugin crate installs `assert_no_alloc` as *that* crate's test allocator and runs
   `run` for many blocks — including blocks where the settings changed (`set_settings` runs) — inside the guard.
3. The host test's documentation says what it does and does not prove.

Parameter *values* cannot be changed from the test (nice-plug's setters are `unsafe`, and the plugin crates
forbid `unsafe`); the settings-changed branch is exercised by mutating the private `applied` field so that
`run` sees a difference and takes the `set_settings` path.

**Files:**
- Modify: `plugins/compressor/Cargo.toml` (`[dev-dependencies] assert_no_alloc.workspace = true`)
- Modify: `plugins/compressor/src/plugin.rs` (`start`, `run`, `activate`, `process`, tests)
- Modify: `crates/adapters/engine/tests/clap_realtime.rs:1` (module doc)

**Interfaces:**
- Consumes: `infamous_dsp::{AudioEffect::process, Compressor, CompressorSettings}`, `assert_no_alloc::{assert_no_alloc, AllocDisabler}`.
- Produces: private `fn start(&mut self, rate: SampleRate)`, private `fn run(&mut self, channels: &mut [&mut [f32]]) -> ProcessStatus` on `InfamousCompressor`.

- [ ] **Step 1: Write the failing test**

In `plugins/compressor/Cargo.toml` add:

```toml
[dev-dependencies]
assert_no_alloc.workspace = true
```

In `plugins/compressor/src/plugin.rs`, extend `mod tests`:

```rust
    use assert_no_alloc::assert_no_alloc;
    use infamous_units::Db;

    /// `assert_no_alloc` aborts when code inside its guard allocates; elsewhere this behaves like
    /// the system allocator. Debug builds only: the guard is a no-op in release. It is *this*
    /// crate's test allocator — the one the plugin's own code runs under — which the host's
    /// tests, loading the plugin as a separate library, cannot reach (review finding I4).
    #[cfg(debug_assertions)]
    #[global_allocator]
    static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

    #[test]
    fn processing_a_block_allocates_nothing() {
        let mut plugin = InfamousCompressor::default();
        plugin.start(SampleRate(48_000));
        let (mut left, mut right) = (vec![0.5_f32; 512], vec![-0.4_f32; 512]);
        // The first block belongs to activation, outside the guard.
        assert!(matches!(
            plugin.run(&mut [&mut left, &mut right]),
            ProcessStatus::Normal
        ));
        assert_no_alloc(|| {
            for round in 0..200_u32 {
                if round % 2 == 0 {
                    // The host changed a parameter: `run` sees different settings and applies
                    // them to the DSP.
                    plugin.applied.threshold = Db(-6.0 - f32::from(round as u16 % 50));
                }
                let _ = plugin.run(&mut [&mut left, &mut right]);
            }
        });
    }

    #[test]
    fn processing_before_activation_is_an_error_not_a_panic() {
        let mut plugin = InfamousCompressor::default();
        let mut block = vec![0.1_f32; 64];
        assert!(matches!(
            plugin.run(&mut [&mut block]),
            ProcessStatus::Error(_)
        ));
        assert!(block.iter().all(|v| *v == 0.1), "the block must stay untouched");
    }
```

(`Db` is `infamous_units::Db`, a dependency of the plugin already. `Compressor::process` is
`AudioEffect::process`, imported at the top of the file.)

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p infamous-plugin-compressor --lib processing_`
Expected: FAIL to compile — `no method named start` / `run` on `InfamousCompressor`.

- [ ] **Step 3: Implement**

In `plugin.rs`, add next to `impl Default`:

```rust
impl InfamousCompressor {
    /// Creates the DSP for `rate` from the current parameter values. `activate` calls it; the tests
    /// call it without a host.
    fn start(&mut self, rate: SampleRate) {
        let settings = self.params.settings();
        self.compressor = Some(Compressor::new(rate, settings));
        self.applied = settings.clamped();
    }

    /// The audio work of one block, on plain slices. `process` is only the unwrapping of
    /// nice-plug's `Buffer` around this, so the allocation test can run it without a host.
    fn run(&mut self, channels: &mut [&mut [f32]]) -> ProcessStatus {
        let Some(compressor) = self.compressor.as_mut() else {
            return ProcessStatus::Error("process called before activate");
        };
        let settings = self.params.settings().clamped();
        if settings != self.applied {
            compressor.set_settings(settings);
            self.applied = settings;
        }
        compressor.process(channels);
        ProcessStatus::Normal
    }
}
```

`activate` body becomes `self.start(SampleRate(config.sample_rate as u32)); true`; `process` becomes
`self.run(buffer.as_slice())` (keep the unused-argument underscores).

- [ ] **Step 4: Run to verify it passes**

Run: `cargo test -p infamous-plugin-compressor --lib`
Expected: PASS. If `processing_a_block_allocates_nothing` aborts with "Allocation within an
assert_no_alloc section", that is a **real finding**: find the allocation (`RUST_BACKTRACE=1`, or run
under `gdb`/`rr` with a breakpoint on `__rust_alloc`), fix it in `plugins/compressor` or
`crates/dsp/src/compressor/` (a preallocated buffer, not a `Vec` in `set_settings`), keep the test, and
say what it was in the ledger note. Then run `cargo test -p infamous-adapter-engine --test clap_realtime`
and `--test clap_effect` — the host-level equivalence tests must still pass.

- [ ] **Step 4b: Mutation check — the guard really bites**

Temporarily add `let leak = vec![0_u8; 64]; std::hint::black_box(&leak);` at the top of `run`, run
`cargo test -p infamous-plugin-compressor --lib processing_a_block_allocates_nothing` and expect the test
process to abort (`SIGABRT`, "Allocation within an assert_no_alloc section"); then remove the two lines.
A guard that cannot fail is not a guard.

- [ ] **Step 5: Correct the host test's claim**

Replace the first line of `crates/adapters/engine/tests/clap_realtime.rs`:

```rust
//! The host's audio-thread work on a plugin must not allocate.
//!
//! What this proves: `ClapEffect::process` and `ClapEffect::flush_params` — the host wrapper — allocate
//! nothing, including with a full parameter queue and a plugin that floods its output events.
//!
//! What it cannot prove: that the *plugin's own* code allocates nothing. The plugins are separate
//! `cdylib`s with their own copy of the standard library and their own allocator, which this
//! binary's `assert_no_alloc` allocator never sees. The first-party compressor has its own
//! guard in `plugins/compressor/src/plugin.rs` (`processing_a_block_allocates_nothing`); a
//! third-party plugin is outside any guarantee we can test.
```

(keep the existing `#![allow(…)]` line below it.)

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add plugins/compressor crates/adapters/engine/tests/clap_realtime.rs Cargo.lock
git commit -m "test(compressor): guard the plugin's own audio code against allocation"
```
