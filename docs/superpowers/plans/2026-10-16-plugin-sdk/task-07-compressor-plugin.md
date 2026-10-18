# Task 7 — `plugins/compressor` as a CLAP plugin

> This is Task 7 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 7: `plugins/compressor` — the first-party compressor as a CLAP plugin

**Files:**
- Create: `plugins/compressor/Cargo.toml`, `plugins/compressor/src/lib.rs`,
  `plugins/compressor/src/params.rs`, `plugins/compressor/src/plugin.rs`
- Modify: `Cargo.toml` (workspace member and workspace dependency `infamous-plugin-compressor`)

**Interfaces:**
- Consumes: `infamous_dsp::{AudioEffect, Compressor, CompressorSettings, ATTACK_RANGE,
  MAKEUP_RANGE, RATIO_RANGE, RELEASE_RANGE, THRESHOLD_MAX, THRESHOLD_MIN, WET_RANGE}` (Task 2);
  `infamous_plugin_sdk::{EMAIL, URL, VENDOR, clap_id, db_param, milliseconds_param, percent_param,
  ratio_param}` (Task 6); `infamous_units::{Db, Milliseconds, SampleRate}`; and
  `nice_plug::prelude::*` via the `nice-plug` workspace dependency of Task 5.
- Produces (`infamous-plugin-compressor`, `[lib] name = "infamous_compressor"`,
  `crate-type = ["cdylib", "rlib"]`):
  - `CompressorParams` with `#[derive(Params)]`, `Default` and `settings(&self) ->
    CompressorSettings`; parameter ids `threshold`, `ratio`, `attack`, `release`, `makeup`, `wet`
    — written into projects and presets, so they must never change.
  - `InfamousCompressor` implementing `nice_plug::prelude::Plugin` (name "Infamous Compressor",
    stereo first, mono second) and `ClapPlugin` (`CLAP_ID = "com.hai-fai.infamous.compressor"`,
    features `AudioEffect`, `Compressor`, `Mono`, `Stereo`), exported by `nice_export_clap!`.

**What this task is, and is not.** Design decision D2: a plugin must be loadable by a foreign
DAW, so it is built on `plugin-sdk` and `infamous-dsp` and **must not depend on
`infamous-domain`**: its `[dependencies]` are exactly `infamous-dsp`, `infamous-plugin-sdk`,
`infamous-units` and `nice-plug`. Task 1's `a_plugin_may_use_the_sdk_but_not_the_domain` fails
`cargo xtask arch-check` if `infamous-domain` or an adapter ever creeps in. `crate-type =
["cdylib", "rlib"]`: the `cdylib` is what a host loads, the `rlib` what `cargo test -p` links.
`nice-plug.workspace = true` inherits `default-features = false` from Task 5, keeping the GUI
stack out of a headless build. This task only makes the library build and behave: packaging the
artifact as a verified `infamous-compressor.clap` bundle is Task 19, and `clap-validator` in CI
is Task 20 — both later, separate tasks.

Behaviour the tests pin down:

- Six parameters whose defaults are `CompressorSettings::default()` except `wet`, which is 100 %
  (a compressor you insert is meant to work), and whose ranges are the matching `infamous-dsp`
  range constants, so any value a host can reach is one `CompressorSettings::clamped` accepts.
- `activate` builds the `Compressor` at `config.sample_rate`: every buffer the plugin touches
  exists by then, so the real-time rules leave `process` no allocation to do.
- `process` returns `ProcessStatus::Error("process called before activate")` if it runs before
  `activate`; otherwise it calls `set_settings` only when the clamped settings differ from
  `applied`, then hands the buffer to `AudioEffect::process`, which serves the mono and the stereo
  layout alike. No allocation, no locking, no logging. `reset` clears the DSP state on seek. There
  is no editor: hosts show their generic parameter UI until sub-project 3's `ui-kit` arrives.

- [x] **Step 1: Write the failing tests**

Create the crate with only its `#[cfg(test)]` modules and wire it into the workspace. If
`infamous-plugin-sdk` or `nice-plug` is missing from `[workspace.dependencies]`, Tasks 5 and 6
have not run — stop rather than adding them here.

`plugins/compressor/Cargo.toml`:

```toml
[package]
name = "infamous-plugin-compressor"
description = "The infamous-audio compressor as a CLAP plugin."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[lib]
name = "infamous_compressor"
crate-type = ["cdylib", "rlib"]

[dependencies]
infamous-dsp.workspace = true
infamous-plugin-sdk.workspace = true
infamous-units.workspace = true
nice-plug.workspace = true

[lints]
workspace = true
```

Root `Cargo.toml` — add `"plugins/compressor",` after `"apps/cli",` in `members`, and the
dependency right after `infamous-plugin-sdk`:

```toml
infamous-plugin-sdk = { path = "crates/plugin-sdk" }
infamous-plugin-compressor = { path = "plugins/compressor" }
```

`plugins/compressor/src/lib.rs` (module wiring; the export arrives in Step 3):

```rust
mod params;
mod plugin;

pub use params::CompressorParams;
pub use plugin::InfamousCompressor;
```

`plugins/compressor/src/params.rs` — tests only for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use nice_plug::prelude::Param;

    #[test]
    fn parameter_ids_are_stable() {
        let params = CompressorParams::default();
        let mut ids: Vec<String> = params
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect();
        ids.sort();
        assert_eq!(
            ids,
            ["attack", "makeup", "ratio", "release", "threshold", "wet"]
        );
    }

    #[test]
    fn defaults_map_to_the_dsp_defaults_except_wet() {
        let settings = CompressorParams::default().settings();
        let expected = CompressorSettings {
            wet_pct: 100.0,
            ..CompressorSettings::default()
        };
        assert_eq!(settings, expected);
    }

    #[test]
    fn the_parameter_ranges_are_the_dsp_ranges() {
        let p = CompressorParams::default();
        assert_eq!(p.threshold.preview_plain(0.0), THRESHOLD_MIN.0);
        assert_eq!(p.threshold.preview_plain(1.0), THRESHOLD_MAX.0);
        assert!((p.ratio.preview_plain(1.0) - RATIO_RANGE.1).abs() < 1e-4);
        assert!((p.attack.preview_plain(0.0) - ATTACK_RANGE.0.0).abs() < 1e-4);
        assert!((p.release.preview_plain(1.0) - RELEASE_RANGE.1.0).abs() < 1e-2);
        assert_eq!(p.makeup.preview_plain(1.0), MAKEUP_RANGE.1.0);
        assert_eq!(p.wet.preview_plain(1.0), WET_RANGE.1);
    }
}
```

`plugins/compressor/src/plugin.rs` — tests only for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clap_id_follows_the_project_convention() {
        assert_eq!(
            InfamousCompressor::CLAP_ID,
            "com.hai-fai.infamous.compressor"
        );
    }

    #[test]
    fn stereo_is_the_default_layout_and_mono_is_offered() {
        assert_eq!(LAYOUTS[0].main_input_channels, NonZeroU32::new(2));
        assert_eq!(LAYOUTS[1].main_input_channels, NonZeroU32::new(1));
        assert_eq!(LAYOUTS[1].main_output_channels, NonZeroU32::new(1));
    }

    #[test]
    fn the_plugin_reports_the_workspace_version() {
        assert_eq!(InfamousCompressor::VERSION, env!("CARGO_PKG_VERSION"));
    }
}
```

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-plugin-compressor`
Expected: FAIL to compile — `lib.rs` cannot resolve `params::CompressorParams` nor
`plugin::InfamousCompressor`, and the test bodies cannot find `CompressorParams`,
`CompressorSettings`, `LAYOUTS` or `InfamousCompressor`.

- [x] **Step 3: Implement**

`plugins/compressor/src/params.rs`, above the tests:

```rust
//! Parameters of the compressor. The ids (`#[id = ...]`) are saved in projects and presets and
//! must never change.

use infamous_dsp::{
    ATTACK_RANGE, CompressorSettings, MAKEUP_RANGE, RATIO_RANGE, RELEASE_RANGE, THRESHOLD_MAX,
    THRESHOLD_MIN, WET_RANGE,
};
use infamous_plugin_sdk::{db_param, milliseconds_param, percent_param, ratio_param};
use infamous_units::{Db, Milliseconds};
use nice_plug::prelude::{FloatParam, Params};

/// The six compressor parameters.
#[derive(Params)]
pub struct CompressorParams {
    /// Level above which compression starts.
    #[id = "threshold"]
    pub threshold: FloatParam,
    /// Compression ratio.
    #[id = "ratio"]
    pub ratio: FloatParam,
    /// Envelope attack time.
    #[id = "attack"]
    pub attack: FloatParam,
    /// Envelope release time.
    #[id = "release"]
    pub release: FloatParam,
    /// Gain applied to the compressed signal.
    #[id = "makeup"]
    pub makeup: FloatParam,
    /// Share of the compressed signal in the output.
    #[id = "wet"]
    pub wet: FloatParam,
}

impl Default for CompressorParams {
    fn default() -> Self {
        let d = CompressorSettings::default();
        Self {
            threshold: db_param("Threshold", d.threshold, (THRESHOLD_MIN, THRESHOLD_MAX)),
            ratio: ratio_param("Ratio", d.ratio, RATIO_RANGE),
            attack: milliseconds_param("Attack", d.attack, ATTACK_RANGE),
            release: milliseconds_param("Release", d.release, RELEASE_RANGE),
            makeup: db_param("Makeup", d.makeup, MAKEUP_RANGE),
            // A compressor you insert is meant to work: fully wet, unlike the v0.11.0 default.
            wet: percent_param("Wet", 100.0, WET_RANGE),
        }
    }
}

impl CompressorParams {
    /// The current parameter values as DSP settings.
    pub fn settings(&self) -> CompressorSettings {
        CompressorSettings {
            threshold: Db(self.threshold.value()),
            ratio: self.ratio.value(),
            attack: Milliseconds(self.attack.value()),
            release: Milliseconds(self.release.value()),
            makeup: Db(self.makeup.value()),
            wet_pct: self.wet.value(),
        }
    }
}
```

`plugins/compressor/src/plugin.rs`, above the tests:

```rust
//! The `nice-plug` plugin around the DSP compressor.

use std::num::NonZeroU32;
use std::sync::Arc;

use infamous_dsp::{AudioEffect, Compressor, CompressorSettings};
use infamous_plugin_sdk::{EMAIL, URL, VENDOR, clap_id};
use infamous_units::SampleRate;
use nice_plug::prelude::*;

use crate::CompressorParams;

/// Stereo first (the default layout), mono second.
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

/// The compressor plugin.
pub struct InfamousCompressor {
    params: Arc<CompressorParams>,
    /// Created in `activate`, when the sample rate is known.
    compressor: Option<Compressor>,
    applied: CompressorSettings,
}

impl Default for InfamousCompressor {
    fn default() -> Self {
        Self {
            params: Arc::new(CompressorParams::default()),
            compressor: None,
            applied: CompressorSettings::default(),
        }
    }
}

impl Plugin for InfamousCompressor {
    const NAME: &'static str = "Infamous Compressor";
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
        _layout: &AudioIOLayout,
        config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        let settings = self.params.settings();
        self.compressor = Some(Compressor::new(
            SampleRate(config.sample_rate as u32),
            settings,
        ));
        self.applied = settings.clamped();
        true
    }

    fn reset(&mut self) {
        if let Some(compressor) = self.compressor.as_mut() {
            compressor.reset();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let Some(compressor) = self.compressor.as_mut() else {
            return ProcessStatus::Error("process called before activate");
        };
        let settings = self.params.settings().clamped();
        if settings != self.applied {
            compressor.set_settings(settings);
            self.applied = settings;
        }
        compressor.process(buffer.as_slice());
        ProcessStatus::Normal
    }
}

impl ClapPlugin for InfamousCompressor {
    const CLAP_ID: &'static str = clap_id!("compressor");
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("VCA feed-forward compressor with a soft knee");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Compressor,
        ClapFeature::Mono,
        ClapFeature::Stereo,
    ];
}
```

Now that `InfamousCompressor` exists, add this last line to `plugins/compressor/src/lib.rs`:

```rust
nice_plug::nice_export_clap!(InfamousCompressor);
```

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-plugin-compressor`, then `cargo build -p infamous-plugin-compressor`
Expected: PASS — `parameter_ids_are_stable`, `defaults_map_to_the_dsp_defaults_except_wet`,
`the_parameter_ranges_are_the_dsp_ranges`, `the_clap_id_follows_the_project_convention`,
`stereo_is_the_default_layout_and_mono_is_offered`, `the_plugin_reports_the_workspace_version`;
and the build produces the `infamous_compressor` cdylib next to the rlib.

- [x] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check`, `cargo xtask arch-check` and `mise run rs-check`.
Expected: clean. The crate depends on `infamous-dsp`, `infamous-plugin-sdk`, `infamous-units`
and `nice-plug` only, so the `Plugin` layer rule and
`a_plugin_may_use_the_sdk_but_not_the_domain` hold, and no new dependency enters `Cargo.lock`.

```bash
git add Cargo.toml Cargo.lock plugins/compressor
git commit -m "feat(plugins): add the compressor CLAP plugin on nice-plug"
```
