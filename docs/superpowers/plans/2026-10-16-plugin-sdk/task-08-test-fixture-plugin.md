# Task 8 — `plugins/test-fixture` for the host tests

> This is Task 8 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 8: `plugins/test-fixture` for the host tests

**Files:**
- Create: `plugins/test-fixture/Cargo.toml`, `plugins/test-fixture/src/lib.rs`
- Modify: `Cargo.toml` (workspace member and workspace dependency)

**Interfaces:**
- Consumes: `infamous_plugin_sdk::{EMAIL, URL, VENDOR, clap_id, db_param}` (Task 6),
  `infamous_units::Db` (Task 1), `nice_plug::prelude::*` (the `nice-plug` workspace dependency
  added in Task 5).
- Produces (`infamous-plugin-fixture`, `cdylib` + `rlib`, library name `infamous_fixture`):
  - `MAX_LATENCY: usize = 4_096` — largest delay and reported latency, in frames.
  - `FixtureParams { gain: FloatParam, latency: IntParam, fail: BoolParam }`, CLAP ids `gain`,
    `latency`, `fail`.
  - `Fixture`, implementing `nice_plug::prelude::Plugin` and `ClapPlugin`
    (`CLAP_ID = "com.hai-fai.infamous.test-fixture"`), exported with
    `nice_plug::nice_export_clap!(Fixture)`.

The fixture is a real CLAP plugin that exists only for this plan's host tests. It is deterministic,
it never touches the disk, and the host builds it from source in the test process, so the engine's
tests can drive latency compensation, restarts and error handling against a plugin that behaves
exactly as written here. It is never packaged (Task 19) and never shipped.

Its three parameters are the knobs the tests turn:

- **`gain`** — `FloatParam` in dB, default 0, range −60…+24, unit `" dB"`, step 0.1 (built with
  `db_param`). Linear gain applied to every sample the delay line hands back.
- **`latency`** — `IntParam` in frames, default 0, range 0…`MAX_LATENCY`. It is both the delay the
  plugin applies and the latency it reports. `activate` latches it into `active_delay` and calls
  `context.set_latency_samples`; if the parameter moves while the plugin runs, `process` calls
  `set_latency_samples` again, which is how a plugin tells the host to restart it and recompute
  the PDC (design decision D8, review focus 5).
- **`fail`** — `BoolParam`, default false. While true, `process` returns
  `ProcessStatus::Error("fixture failure requested")` instead of processing, so the host's failure
  path can be driven from a real plugin rather than a fake.

Behaviour the tests rely on:

- Two I/O layouts: stereo in/stereo out and mono in/mono out.
- `activate` allocates one ring of `MAX_LATENCY + 1` samples per channel — every buffer a plugin
  touches is allocated before the audio callback, as the real-time rules require.
- The delay in force (`active_delay`) changes **only** on (re)activation. A test that changes the
  `latency` parameter must expect the host to restart the plugin before it hears the new delay.
- `reset` zeroes the rings. Ring delay plus gain is the entire DSP.
- CLAP id `com.hai-fai.infamous.test-fixture`, description "Test fixture, not for users",
  features `audio-effect` and `utility`.

- [x] **Step 1: Write the failing tests**

Create `plugins/test-fixture/Cargo.toml`:

```toml
[package]
name = "infamous-plugin-fixture"
description = """Test fixture CLAP plugin: gain, adjustable latency and a failure \
    switch. Never shipped."""
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[lib]
name = "infamous_fixture"
crate-type = ["cdylib", "rlib"]

[dependencies]
infamous-plugin-sdk.workspace = true
infamous-units.workspace = true
nice-plug.workspace = true

[lints]
workspace = true
```

The `description` is one string; the line break is a TOML line continuation and changes nothing in
the value. `infamous-plugin-sdk` and `nice-plug` are workspace dependencies from Tasks 5 and 6 —
if either is missing, that task has not run yet; stop rather than adding it here.

Create `plugins/test-fixture/src/lib.rs` with **only** its test module for now (the implementation
is Step 3):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_not_a_product_id() {
        assert_eq!(Fixture::CLAP_ID, "com.hai-fai.infamous.test-fixture");
    }

    #[test]
    fn the_default_latency_is_zero() {
        assert_eq!(FixtureParams::default().latency.value(), 0);
    }
}
```

Wire the crate into the workspace in the root `Cargo.toml`: add `"plugins/test-fixture",` after
`"plugins/compressor",` in `members`, and add the workspace dependency right after
`infamous-plugin-compressor`:

```toml
infamous-plugin-compressor = { path = "plugins/compressor" }
infamous-plugin-fixture = { path = "plugins/test-fixture" }
```

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-plugin-fixture`
Expected: FAIL to compile (`Fixture` and `FixtureParams` are not found).

- [x] **Step 3: Implement**

`plugins/test-fixture/src/lib.rs`, above the tests written in Step 1:

```rust
//! A CLAP plugin for tests of the host (`com.hai-fai.infamous.test-fixture`).
//!
//! It applies a gain, delays the signal by a settable number of frames and reports exactly that
//! latency, and it can be told to fail. That lets the host tests cover latency compensation,
//! restarts and error handling with a real plugin. It is not bundled or shipped.

use std::num::NonZeroU32;
use std::sync::Arc;

use infamous_plugin_sdk::{EMAIL, URL, VENDOR, clap_id, db_param};
use infamous_units::Db;
use nice_plug::prelude::*;

/// Largest delay (and reported latency) in frames.
pub const MAX_LATENCY: usize = 4_096;

/// Parameters of the fixture.
#[derive(Params)]
pub struct FixtureParams {
    /// Gain in dB.
    #[id = "gain"]
    pub gain: FloatParam,
    /// Delay in frames, reported as latency.
    #[id = "latency"]
    pub latency: IntParam,
    /// While set, `process` reports an error.
    #[id = "fail"]
    pub fail: BoolParam,
}

impl Default for FixtureParams {
    fn default() -> Self {
        Self {
            gain: db_param("Gain", Db(0.0), (Db(-60.0), Db(24.0))),
            latency: IntParam::new(
                "Latency",
                0,
                IntRange::Linear {
                    min: 0,
                    max: MAX_LATENCY as i32,
                },
            ),
            fail: BoolParam::new("Fail", false),
        }
    }
}

const LAYOUTS: &[AudioIOLayout] = &[
    AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    },
    AudioIOLayout {
        main_input_channels: NonZeroU32::new(1),
        main_output_channels: NonZeroU32::new(1),
        ..AudioIOLayout::const_default()
    },
];

/// The fixture plugin.
pub struct Fixture {
    params: Arc<FixtureParams>,
    /// Per channel a ring of `MAX_LATENCY + 1` samples, allocated in `activate`.
    rings: Vec<Vec<f32>>,
    write: usize,
    /// Delay in force; changes only when the host (re)activates the plugin.
    active_delay: usize,
    /// Latency last announced to the host.
    reported: i32,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            params: Arc::new(FixtureParams::default()),
            rings: Vec::new(),
            write: 0,
            active_delay: 0,
            reported: 0,
        }
    }
}

impl Plugin for Fixture {
    const NAME: &'static str = "Infamous Test Fixture";
    const VENDOR: &'static str = VENDOR;
    const URL: &'static str = URL;
    const EMAIL: &'static str = EMAIL;
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = LAYOUTS;

    type Editor = ();
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn activate(
        &mut self,
        layout: &AudioIOLayout,
        _config: &BufferConfig,
        context: &mut impl ActivateContext<Self>,
    ) -> bool {
        let channels = layout.main_output_channels.map_or(2, NonZeroU32::get) as usize;
        self.rings = vec![vec![0.0; MAX_LATENCY + 1]; channels];
        self.write = 0;
        self.reported = self.params.latency.value();
        self.active_delay = (self.reported as usize).min(MAX_LATENCY);
        context.set_latency_samples(self.reported as u32);
        true
    }

    fn reset(&mut self) {
        for ring in &mut self.rings {
            ring.fill(0.0);
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        if self.params.fail.value() {
            return ProcessStatus::Error("fixture failure requested");
        }
        let wanted = self.params.latency.value();
        if wanted != self.reported {
            // Asking the host to restart the plugin is what makes the new delay take effect.
            self.reported = wanted;
            context.set_latency_samples(wanted as u32);
        }
        let delay = self.active_delay;
        let gain = Db(self.params.gain.value()).to_linear();
        let size = MAX_LATENCY + 1;
        for (channel, ring) in buffer.as_slice().iter_mut().zip(self.rings.iter_mut()) {
            let mut write = self.write;
            for sample in channel.iter_mut() {
                ring[write] = *sample;
                let read = (write + size - delay) % size;
                *sample = ring[read] * gain;
                write = (write + 1) % size;
            }
        }
        self.write = (self.write + buffer.samples()) % size;
        ProcessStatus::Normal
    }
}

impl ClapPlugin for Fixture {
    const CLAP_ID: &'static str = clap_id!("test-fixture");
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Test fixture, not for users");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::Utility];
}

nice_plug::nice_export_clap!(Fixture);
```

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-plugin-fixture`
Expected: PASS (`the_id_is_not_a_product_id`, `the_default_latency_is_zero`).

- [x] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check`, `cargo xtask arch-check` and `mise run rs-check`.
Expected: clean. The fixture depends on `units` and `plugin-sdk` only, so the `Plugin` layer rule
in `xtask arch-check` is satisfied.

```bash
git add Cargo.toml Cargo.lock plugins/test-fixture
git commit -m "feat(plugins): add the test fixture plugin for the host tests"
```
