# Task 1 — `units` crate and the `arch-check` update

> This is Task 1. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

### Task 1: `units` crate and the `arch-check` update

**Files:**
- Create: `crates/units/Cargo.toml`, `crates/units/src/lib.rs`
- Modify: `Cargo.toml` (member, workspace dependency), `crates/domain/Cargo.toml`,
  `crates/dsp/Cargo.toml`, `crates/mir/Cargo.toml`, `xtask/src/arch.rs`

**Interfaces:**
- Consumes: the workspace from sub-project 0.
- Produces (`infamous_units`):
  `Db(pub f32)` with `Db::ZERO`, `to_linear(self) -> f32`, `from_linear(f32) -> Db`;
  `Hz(pub f32)`; `Seconds(pub f64)`; `SampleRate(pub u32)` with
  `frames_in(self, Seconds) -> FrameCount`; `FrameCount(pub u64)` with
  `to_seconds(self, SampleRate) -> Seconds`, `saturating_sub`, `min`. All derive
  `Debug, Clone, Copy, PartialEq, PartialOrd` (`FrameCount`, `SampleRate` also `Eq, Ord, Hash`).
  `xtask`: `Layer::Units`; every layer except `Tool` may depend on `Units`.

- [x] **Step 1: Write the failing tests in `crates/units/src/lib.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_round_trips_through_linear_gain() {
        assert!((Db(0.0).to_linear() - 1.0).abs() < 1e-6);
        assert!((Db(-6.0206).to_linear() - 0.5).abs() < 1e-4);
        assert!((Db::from_linear(2.0).0 - 6.0206).abs() < 1e-3);
        assert_eq!(Db::from_linear(0.0), Db(-120.0));
    }

    #[test]
    fn seconds_and_frames_convert_at_a_rate() {
        let rate = SampleRate(48_000);
        assert_eq!(rate.frames_in(Seconds(0.5)), FrameCount(24_000));
        assert!((FrameCount(48_000).to_seconds(rate).0 - 1.0).abs() < 1e-12);
    }

    #[test]
    fn frame_counts_saturate() {
        assert_eq!(FrameCount(3).saturating_sub(FrameCount(5)), FrameCount(0));
        assert_eq!(FrameCount(3).min(FrameCount(5)), FrameCount(3));
    }
}
```

- [x] **Step 2: Run to verify failure**

Register the crate first: add `"crates/units"` to `members` and
`infamous-units = { path = "crates/units" }` to `[workspace.dependencies]` in the root
`Cargo.toml`; create `crates/units/Cargo.toml` (same shape as the other skeleton crates, package
`infamous-units`, `[lints] workspace = true`).

Run: `cargo test -p infamous-units`
Expected: FAIL to compile (`Db` etc. not found).

- [x] **Step 3: Implement above the tests**

```rust
//! Unit newtypes shared by every layer: decibels, frequencies, time and frame counts.
//!
//! Mixing up dB and linear gain or samples and seconds is the classic audio bug; these types make
//! it a compile error. No dependency on any other crate of this workspace.

/// A level in decibels (power ratio of 20·log10 for amplitudes).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Db(pub f32);

impl Db {
    /// 0 dB, unity gain.
    pub const ZERO: Self = Self(0.0);
    /// Level used for "no signal" when converting from a zero amplitude.
    pub const FLOOR: Self = Self(-120.0);

    /// Linear amplitude factor of this level.
    pub fn to_linear(self) -> f32 {
        10.0_f32.powf(self.0 / 20.0)
    }

    /// Level of a linear amplitude factor; zero or negative maps to [`Db::FLOOR`].
    pub fn from_linear(gain: f32) -> Self {
        if gain <= 0.0 {
            return Self::FLOOR;
        }
        Self((20.0 * gain.log10()).max(Self::FLOOR.0))
    }
}

/// A frequency in hertz.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Hz(pub f32);

/// A duration or position in seconds.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Seconds(pub f64);

/// A number of audio frames (one sample per channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct FrameCount(pub u64);

impl FrameCount {
    /// This many frames as seconds at `rate`.
    pub fn to_seconds(self, rate: SampleRate) -> Seconds {
        Seconds(self.0 as f64 / f64::from(rate.0))
    }

    /// Difference that stops at zero.
    pub fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }

    /// The smaller of two counts.
    pub fn min(self, other: Self) -> Self {
        Self(self.0.min(other.0))
    }
}

/// A sample rate in hertz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SampleRate(pub u32);

impl SampleRate {
    /// Whole frames in `duration`, rounded to nearest.
    pub fn frames_in(self, duration: Seconds) -> FrameCount {
        FrameCount((duration.0 * f64::from(self.0)).round().max(0.0) as u64)
    }
}
```

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-units`
Expected: PASS (3 tests).

- [x] **Step 5: Add the dependency edges and update `arch-check`**

Add `infamous-units.workspace = true` under `[dependencies]` of `crates/domain/Cargo.toml`,
`crates/dsp/Cargo.toml` and `crates/mir/Cargo.toml` (create the section if absent; `mir` already
has `infamous-dsp`).

In `xtask/src/arch.rs`:

1. Add `Units` to the `Layer` enum (doc: `/// \`crates/units\``).
2. In `Layer::of`, add the arm `["crates", "units"] => Some(Self::Units),`.
3. Replace `may_depend_on` with:

```rust
    pub fn may_depend_on(self, target: Self) -> bool {
        match self {
            Self::Units | Self::UiKit | Self::Tool => false,
            Self::Domain | Self::Dsp => target == Self::Units,
            Self::Mir => matches!(target, Self::Units | Self::Dsp),
            Self::Application => {
                matches!(target, Self::Units | Self::Domain | Self::Dsp | Self::Mir)
            }
            Self::Adapter => matches!(
                target,
                Self::Units | Self::Application | Self::Domain | Self::Dsp | Self::Mir
            ),
            Self::App => target != Self::Tool,
            Self::Plugin => matches!(target, Self::Units | Self::Dsp | Self::UiKit),
        }
    }
```

4. Extend the tests module with:

```rust
    #[test]
    fn units_is_the_bottom_layer() {
        assert_eq!(Layer::of(Path::new("crates/units")), Some(Layer::Units));
        assert!(Layer::Domain.may_depend_on(Layer::Units));
        assert!(Layer::Dsp.may_depend_on(Layer::Units));
        assert!(Layer::Adapter.may_depend_on(Layer::Units));
        assert!(!Layer::Units.may_depend_on(Layer::Dsp));
        assert!(!Layer::Domain.may_depend_on(Layer::Dsp));
        assert!(!Layer::Dsp.may_depend_on(Layer::Domain));
    }
```

- [x] **Step 6: Verify and commit**

Run: `cargo test -p xtask && cargo xtask arch-check && cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo deny check`
Expected: all pass, `arch-check: ok`.

```bash
git add Cargo.toml Cargo.lock crates/units crates/domain/Cargo.toml crates/dsp/Cargo.toml crates/mir/Cargo.toml xtask
git commit -m "feat(units): add the units crate and allow it in the layer rules"
```
