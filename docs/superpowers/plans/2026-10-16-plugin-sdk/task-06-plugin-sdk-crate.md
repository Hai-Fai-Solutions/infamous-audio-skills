# Task 6 — `crates/plugin-sdk`: ids and parameter helpers

> This is Task 6 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 6: `crates/plugin-sdk` — ids and parameter helpers

**Files:**
- Create: `crates/plugin-sdk/Cargo.toml`, `crates/plugin-sdk/src/lib.rs`,
  `crates/plugin-sdk/src/ids.rs`, `crates/plugin-sdk/src/params.rs`
- Modify: `Cargo.toml` (workspace member and workspace dependency `infamous-plugin-sdk`)

**Interfaces:**
- Consumes: `infamous_units::{Db, Milliseconds}` (Tasks 1–2) and the workspace dependency
  `nice-plug` declared in Task 5 (`nice_plug::formatters`,
  `nice_plug::prelude::{FloatParam, FloatRange}`).
- Produces (`infamous-plugin-sdk`):
  - `CLAP_ID_PREFIX: &str = "com.hai-fai.infamous."`, `VENDOR: &str`, `URL: &str`, `EMAIL: &str`.
  - `clap_id!(name: literal) -> &'static str` — `concat!` of prefix and name, exported with
    `#[macro_export]`.
  - `db_param(name: &str, default: Db, range: (Db, Db)) -> FloatParam` — linear, unit `" dB"`,
    step 0.1.
  - `milliseconds_param(name: &str, default: Milliseconds, range: (Milliseconds, Milliseconds))
    -> FloatParam` — skewed with `FloatRange::skew_factor(-2.0)`, unit `" ms"`, step 0.1.
  - `ratio_param(name: &str, default: f32, range: (f32, f32)) -> FloatParam` — skewed with
    `FloatRange::skew_factor(-1.0)`, shown and parsed as `n:1`.
  - `percent_param(name: &str, default: f32, range: (f32, f32)) -> FloatParam` — linear, unit
    `" %"`, whole numbers only, step 1.0.

**The layer rule, stated once.** `shared-constraints.md` allows the SDK exactly two workspace
edges outward: `plugin-sdk → units` and `plugin-sdk → dsp` (design decision D2: a plugin must be
loadable by a foreign DAW, so it can never be built on our domain types). This crate as written
declares `infamous-units` plus the external `nice-plug`; `infamous-dsp` would be allowed, but
nothing here touches audio. The edges going the other way are forbidden: neither
`crates/adapters/*`, nor `crates/application`, nor `crates/dsp` may depend on
`infamous-plugin-sdk` — only `plugins/*` (and the `apps/*` composition roots, which may depend on
everything). That is the "The SDK is one-way" rule: the host reaches plugins through CLAP only,
never through this crate. Task 1's `cargo xtask arch-check` tests enforce both directions —
`plugin_sdk_sits_between_dsp_and_the_plugins`, `an_adapter_depending_on_the_sdk_is_a_violation`
and `a_plugin_may_use_the_sdk_but_not_the_domain` — so a stray edge fails the gate instead of
surviving as a convention. `crates/plugin-sdk` does not exist on disk until this task, so Task 1's
rules could only be tested on synthetic data; here they become real.

- [ ] **Step 1: Write the failing tests**

Create the crate with only its `#[cfg(test)]` modules, wire it into the workspace, and give
`lib.rs` its final content. If `nice-plug` is missing from `[workspace.dependencies]`, Task 5 has
not run — stop rather than adding it here.

`crates/plugin-sdk/Cargo.toml`:

```toml
[package]
name = "infamous-plugin-sdk"
description = "Conventions and helpers shared by the infamous-audio CLAP plugins."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-units.workspace = true
nice-plug.workspace = true

[lints]
workspace = true
```

Root `Cargo.toml` — add `"crates/plugin-sdk",` after `"crates/mir",` in `members`, and the
dependency right after `infamous-mir`:

```toml
infamous-mir = { path = "crates/mir" }
infamous-plugin-sdk = { path = "crates/plugin-sdk" }
```

`crates/plugin-sdk/src/lib.rs` (already final):

```rust
//! Conventions and helpers shared by the infamous-audio CLAP plugins.
//!
//! The SDK wraps the plugin framework (`nice-plug`) so that every plugin names, scales and
//! formats its parameters the same way, and so that the framework is bumped in one place.
//! Plugins call their algorithm in `infamous-dsp`; nothing here touches audio.

mod ids;
mod params;

pub use ids::{CLAP_ID_PREFIX, EMAIL, URL, VENDOR};
pub use params::{db_param, milliseconds_param, percent_param, ratio_param};
```

`crates/plugin-sdk/src/ids.rs` — tests only for now (the implementation is Step 3):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_macro_agrees_with_the_prefix_constant() {
        assert_eq!(clap_id!("x"), format!("{CLAP_ID_PREFIX}x"));
    }
}
```

`crates/plugin-sdk/src/params.rs` — tests only for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use nice_plug::prelude::Param;

    #[test]
    fn db_parameters_map_linearly_and_show_the_unit() {
        let p = db_param("Threshold", Db(-24.0), (Db(-60.0), Db(0.0)));
        assert_eq!(p.default_plain_value(), -24.0);
        assert!((p.preview_normalized(-30.0) - 0.5).abs() < 1e-6);
        assert_eq!(
            p.normalized_value_to_string(p.preview_normalized(-30.0), true),
            "-30.0 dB"
        );
    }

    #[test]
    fn millisecond_parameters_give_the_short_values_more_room() {
        let p = milliseconds_param(
            "Attack",
            Milliseconds(10.0),
            (Milliseconds(0.1), Milliseconds(100.0)),
        );
        // Half of the control travel is far below half of the range.
        assert!(p.preview_plain(0.5) < 50.0);
        assert!((p.preview_plain(0.0) - 0.1).abs() < 1e-5);
        assert!((p.preview_plain(1.0) - 100.0).abs() < 1e-3);
    }

    #[test]
    fn ratio_parameters_round_trip_through_text() {
        let p = ratio_param("Ratio", 4.0, (1.0, 20.0));
        let text = p.normalized_value_to_string(p.default_normalized_value(), false);
        assert_eq!(text, "4.0:1");
        let back = p.string_to_normalized_value("4.0:1").unwrap();
        assert!((p.preview_plain(back) - 4.0).abs() < 0.01);
    }

    #[test]
    fn percent_parameters_show_whole_numbers() {
        let p = percent_param("Wet", 100.0, (0.0, 100.0));
        assert_eq!(p.normalized_value_to_string(0.5, true), "50 %");
        assert_eq!(p.default_plain_value(), 100.0);
    }
}
```

The `.unwrap()` in `ratio_parameters_round_trip_through_text` is inside `#[cfg(test)]`, which
`clippy.toml` exempts from `unwrap_used`.

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-plugin-sdk`
Expected: FAIL to compile — `lib.rs` cannot resolve `ids::{CLAP_ID_PREFIX, EMAIL, URL, VENDOR}`
nor `params::{db_param, milliseconds_param, percent_param, ratio_param}`, and the test bodies
cannot find `clap_id!`, `db_param`, `milliseconds_param`, `ratio_param` or `percent_param`.

- [ ] **Step 3: Implement**

`crates/plugin-sdk/src/ids.rs`, above the tests:

```rust
//! Identity of the plugins.

/// Prefix of every CLAP plugin id of this project.
pub const CLAP_ID_PREFIX: &str = "com.hai-fai.infamous.";
/// Vendor name reported to hosts.
pub const VENDOR: &str = "Hai-Fai Solutions";
/// Vendor web page.
pub const URL: &str = "https://github.com/Hai-Fai-Solutions/infamous-audio-skills";
/// Support address.
pub const EMAIL: &str = "christian.polzer@gmail.com";

/// The CLAP id `com.hai-fai.infamous.<name>` as a `&'static str` constant.
///
/// ```
/// const ID: &str = infamous_plugin_sdk::clap_id!("compressor");
/// assert_eq!(ID, "com.hai-fai.infamous.compressor");
/// ```
#[macro_export]
macro_rules! clap_id {
    ($name:literal) => {
        concat!("com.hai-fai.infamous.", $name)
    };
}
```

`crates/plugin-sdk/src/params.rs`, above the tests:

```rust
//! Typed parameter builders: one look and one scale per kind of value.

use std::sync::Arc;

use infamous_units::{Db, Milliseconds};
use nice_plug::formatters;
use nice_plug::prelude::{FloatParam, FloatRange};

/// A level in dB on a linear scale, shown with one decimal.
pub fn db_param(name: &str, default: Db, range: (Db, Db)) -> FloatParam {
    FloatParam::new(
        name,
        default.0,
        FloatRange::Linear {
            min: range.0.0,
            max: range.1.0,
        },
    )
    .with_unit(" dB")
    .with_step_size(0.1)
}

/// A time in milliseconds on a scale that gives the short values more room.
pub fn milliseconds_param(
    name: &str,
    default: Milliseconds,
    range: (Milliseconds, Milliseconds),
) -> FloatParam {
    FloatParam::new(
        name,
        default.0,
        FloatRange::Skewed {
            min: range.0.0,
            max: range.1.0,
            factor: FloatRange::skew_factor(-2.0),
        },
    )
    .with_unit(" ms")
    .with_step_size(0.1)
}

/// A compression ratio, shown as `n:1`.
pub fn ratio_param(name: &str, default: f32, range: (f32, f32)) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min: range.0,
            max: range.1,
            factor: FloatRange::skew_factor(-1.0),
        },
    )
    .with_value_to_string(formatters::v2s_compression_ratio(1))
    .with_string_to_value(formatters::s2v_compression_ratio())
}

/// A share in percent, 0 to 100 by default, shown without decimals.
pub fn percent_param(name: &str, default: f32, range: (f32, f32)) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Linear {
            min: range.0,
            max: range.1,
        },
    )
    .with_unit(" %")
    .with_value_to_string(Arc::new(|value| format!("{value:.0}")))
    .with_step_size(1.0)
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-plugin-sdk`
Expected: PASS — `the_macro_agrees_with_the_prefix_constant`, the four parameter tests, and the
`clap_id!` doctest (six in total).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check`, `cargo xtask arch-check` and `cargo deny check`.
Expected: clean. `nice-plug` first enters `Cargo.lock` here, so the licence pin of
`shared-constraints.md` and `cargo deny check` apply to this commit. `cargo xtask arch-check`
confirms the SDK still has only its `units` edge and that nothing outside `plugins/*` gained one
to it.

```bash
git add Cargo.toml Cargo.lock crates/plugin-sdk
git commit -m "feat(plugin-sdk): add plugin ids and parameter builders"
```
