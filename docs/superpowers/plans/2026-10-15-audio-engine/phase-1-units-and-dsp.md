# Phase 1 — `units` crate and DSP: ramps, pan, crossfade, delay, limiter, loudness

> This is Tasks 1–3. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`../2026-10-15-audio-engine.md`](../2026-10-15-audio-engine.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../specs/2026-10-15-audio-engine-design.md).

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

- [ ] **Step 1: Write the failing tests in `crates/units/src/lib.rs`**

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

- [ ] **Step 2: Run to verify failure**

Register the crate first: add `"crates/units"` to `members` and
`infamous-units = { path = "crates/units" }` to `[workspace.dependencies]` in the root
`Cargo.toml`; create `crates/units/Cargo.toml` (same shape as the other skeleton crates, package
`infamous-units`, `[lints] workspace = true`).

Run: `cargo test -p infamous-units`
Expected: FAIL to compile (`Db` etc. not found).

- [ ] **Step 3: Implement above the tests**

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

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-units`
Expected: PASS (3 tests).

- [ ] **Step 5: Add the dependency edges and update `arch-check`**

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

- [ ] **Step 6: Verify and commit**

Run: `cargo test -p xtask && cargo xtask arch-check && cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo deny check`
Expected: all pass, `arch-check: ok`.

```bash
git add Cargo.toml Cargo.lock crates/units crates/domain/Cargo.toml crates/dsp/Cargo.toml crates/mir/Cargo.toml xtask
git commit -m "feat(units): add the units crate and allow it in the layer rules"
```

---

---
### Task 2: `dsp` primitives — ramps, pan law, crossfade, delay, effect trait

**Files:**
- Create: `crates/dsp/src/ramp.rs`, `pan.rs`, `crossfade.rs`, `delay.rs`, `effect.rs`, `effects.rs`
- Modify: `crates/dsp/src/lib.rs`

**Interfaces:**
- Consumes: `infamous_units::{Db, Hz, SampleRate}` (Task 1).
- Produces (`infamous_dsp`):
  - `Ramp::new(f32)`, `set_target(&mut self, f32, frames: u32)`, `next(&mut self) -> f32`,
    `value(&self) -> f32`, `is_idle(&self) -> bool`.
  - `mono_gains(pan: f32, compensate: bool) -> (f32, f32)`;
    `balance_gains(pan: f32) -> BalanceGains { l_from_l, l_from_r, r_from_r, r_from_l }`;
    `apply_balance(l: &mut [f32], r: &mut [f32], &BalanceGains)`.
  - `FadeShape::{Linear, EqualPower}`; `Crossfade::new(FadeShape, frames: u32)`,
    `next(&mut self) -> (f32 /*old*/, f32 /*new*/)`, `is_done(&self) -> bool`.
  - `DelayLine::new(frames: usize)`, `delay(&self) -> usize`, `process_sample(&mut self, f32) -> f32`,
    `process(&mut self, &mut [f32])`, `reset(&mut self)`.
  - `ChannelSupport::{Either, MonoOnly, StereoOnly}`;
    `trait AudioEffect: Send { fn channel_support(&self) -> ChannelSupport; fn latency(&self) -> u32 { 0 } fn reset(&mut self); fn process(&mut self, channels: &mut [&mut [f32]]); }`.
  - `GainEffect::new(Db)`; `LowPass::new(Hz, q: f32, SampleRate)`.

- [ ] **Step 1: Write the failing tests**

Create the six module files with only their `#[cfg(test)]` modules (below), declare them in
`lib.rs` (`mod ramp; mod pan; mod crossfade; mod delay; mod effect; mod effects;` plus the `pub use`
lines from the interface list), and add `infamous-units.workspace = true` if Task 1 did not.

`ramp.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_reaches_the_target_in_exactly_n_frames() {
        let mut r = Ramp::new(0.0);
        r.set_target(1.0, 4);
        let values: Vec<f32> = (0..6).map(|_| r.next()).collect();
        assert_eq!(values, vec![0.25, 0.5, 0.75, 1.0, 1.0, 1.0]);
        assert!(r.is_idle());
    }

    #[test]
    fn zero_frames_jumps_immediately() {
        let mut r = Ramp::new(0.5);
        r.set_target(2.0, 0);
        assert_eq!(r.next(), 2.0);
        assert!(r.is_idle());
    }

    #[test]
    fn retargeting_mid_ramp_starts_from_the_current_value() {
        let mut r = Ramp::new(0.0);
        r.set_target(1.0, 4);
        r.next();
        r.next(); // 0.5
        r.set_target(0.0, 2);
        assert_eq!(r.next(), 0.25);
        assert_eq!(r.next(), 0.0);
    }
}
```

`pan.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, SQRT_2};

    fn ref_mono(pan: f64, compensate: bool) -> (f64, f64) {
        let x = (pan + 1.0) / 2.0;
        let k = if compensate { SQRT_2 } else { 1.0 };
        ((x * FRAC_PI_2).cos() * k, (x * FRAC_PI_2).sin() * k)
    }

    #[test]
    fn mono_gains_follow_the_equal_power_law() {
        for pan in [-1.0_f32, -0.5, -0.1, 0.3, 0.75, 1.0] {
            for compensate in [false, true] {
                let (l, r) = mono_gains(pan, compensate);
                let (el, er) = ref_mono(f64::from(pan), compensate);
                assert!((f64::from(l) - el).abs() < 1e-6, "pan {pan}");
                assert!((f64::from(r) - er).abs() < 1e-6, "pan {pan}");
            }
        }
    }

    #[test]
    fn mono_centre_is_unity_when_compensated_and_minus_3db_otherwise() {
        assert_eq!(mono_gains(0.0, true), (1.0, 1.0));
        let (l, r) = mono_gains(0.0, false);
        assert!((l - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-7);
        assert_eq!(l, r);
    }

    #[test]
    fn stereo_balance_centre_is_an_exact_passthrough() {
        let g = balance_gains(0.0);
        let mut l = vec![0.3_f32, -0.7, 1e-12];
        let mut r = vec![0.1_f32, 0.9, -1e-12];
        let (l0, r0) = (l.clone(), r.clone());
        apply_balance(&mut l, &mut r, &g);
        assert_eq!(l, l0);
        assert_eq!(r, r0);
    }

    #[test]
    fn stereo_balance_matches_the_w3c_formulas() {
        // pan <= 0: x = pan + 1; outL = L + R*cos(x*pi/2); outR = R*sin(x*pi/2)
        let g = balance_gains(-0.5);
        let (mut l, mut r) = (vec![0.4_f32], vec![0.6_f32]);
        apply_balance(&mut l, &mut r, &g);
        let x = 0.5_f64;
        assert!((f64::from(l[0]) - (0.4 + 0.6 * (x * FRAC_PI_2).cos())).abs() < 1e-6);
        assert!((f64::from(r[0]) - 0.6 * (x * FRAC_PI_2).sin()).abs() < 1e-6);
        // pan > 0: x = pan; outL = L*cos(x*pi/2); outR = R + L*sin(x*pi/2)
        let g = balance_gains(0.25);
        let (mut l, mut r) = (vec![0.4_f32], vec![0.6_f32]);
        apply_balance(&mut l, &mut r, &g);
        let x = 0.25_f64;
        assert!((f64::from(l[0]) - 0.4 * (x * FRAC_PI_2).cos()).abs() < 1e-6);
        assert!((f64::from(r[0]) - (0.6 + 0.4 * (x * FRAC_PI_2).sin())).abs() < 1e-6);
    }

    #[test]
    fn pan_outside_the_range_is_clamped() {
        assert_eq!(mono_gains(5.0, true), mono_gains(1.0, true));
        assert_eq!(balance_gains(-3.0), balance_gains(-1.0));
    }
}
```

`crossfade.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_gains_sum_to_one_and_end_on_the_new_signal() {
        let mut f = Crossfade::new(FadeShape::Linear, 8);
        for _ in 0..8 {
            let (old, new) = f.next();
            assert!((old + new - 1.0).abs() < 1e-6);
        }
        assert!(f.is_done());
        assert_eq!(f.next(), (0.0, 1.0));
    }

    #[test]
    fn equal_power_squares_sum_to_one() {
        let mut f = Crossfade::new(FadeShape::EqualPower, 16);
        for _ in 0..16 {
            let (old, new) = f.next();
            assert!((old * old + new * new - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn zero_length_is_done_immediately() {
        let mut f = Crossfade::new(FadeShape::Linear, 0);
        assert!(f.is_done());
        assert_eq!(f.next(), (0.0, 1.0));
    }
}
```

`delay.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_impulse_appears_after_the_delay() {
        let mut d = DelayLine::new(3);
        let mut buf = vec![1.0, 0.0, 0.0, 0.0, 0.0];
        d.process(&mut buf);
        assert_eq!(buf, vec![0.0, 0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn splitting_the_input_into_blocks_changes_nothing() {
        let input: Vec<f32> = (0..20).map(|i| i as f32).collect();
        let mut whole = input.clone();
        DelayLine::new(5).process(&mut whole);
        let mut split = input;
        let mut d = DelayLine::new(5);
        let (a, b) = split.split_at_mut(7);
        d.process(a);
        d.process(b);
        assert_eq!(whole, split);
    }

    #[test]
    fn zero_delay_is_a_passthrough() {
        let mut d = DelayLine::new(0);
        let mut buf = vec![0.5, -0.5];
        d.process(&mut buf);
        assert_eq!(buf, vec![0.5, -0.5]);
    }
}
```

`effects.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_scales_every_channel() {
        let mut g = GainEffect::new(Db(-6.0206));
        let (mut a, mut b) = (vec![1.0_f32; 4], vec![-1.0_f32; 4]);
        g.process(&mut [&mut a[..], &mut b[..]]);
        assert!((a[0] - 0.5).abs() < 1e-3 && (b[0] + 0.5).abs() < 1e-3);
        assert_eq!(g.channel_support(), ChannelSupport::Either);
    }

    #[test]
    fn lowpass_passes_dc_and_removes_high_frequencies() {
        let mut lp = LowPass::new(Hz(1_000.0), 0.707, SampleRate(48_000));
        let mut dc = vec![1.0_f32; 4_800];
        lp.process(&mut [&mut dc[..]]);
        assert!((dc[4_799] - 1.0).abs() < 1e-3);

        let mut lp = LowPass::new(Hz(1_000.0), 0.707, SampleRate(48_000));
        let mut hf: Vec<f32> = (0..4_800)
            .map(|n| (2.0 * std::f32::consts::PI * 12_000.0 * n as f32 / 48_000.0).sin())
            .collect();
        lp.process(&mut [&mut hf[..]]);
        let peak = hf[2_400..].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(peak < 0.02, "peak {peak}");
    }

    #[test]
    fn lowpass_state_survives_block_boundaries() {
        let input: Vec<f32> = (0..256).map(|n| ((n * 37) % 17) as f32 / 17.0 - 0.5).collect();
        let mut whole = input.clone();
        LowPass::new(Hz(2_000.0), 0.9, SampleRate(44_100)).process(&mut [&mut whole[..]]);
        let mut split = input;
        let mut lp = LowPass::new(Hz(2_000.0), 0.9, SampleRate(44_100));
        let (a, b) = split.split_at_mut(100);
        lp.process(&mut [a]);
        lp.process(&mut [b]);
        assert_eq!(whole, split);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-dsp`
Expected: FAIL to compile (items not found).

- [ ] **Step 3: Implement**

`ramp.rs` (above the tests):

```rust
//! Linear value ramps. State advances per frame, so results never depend on the block size.

/// A value that moves linearly to a target over a number of frames.
#[derive(Debug, Clone, Copy)]
pub struct Ramp {
    current: f32,
    target: f32,
    step: f32,
    remaining: u32,
}

impl Ramp {
    /// A ramp resting at `value`.
    pub fn new(value: f32) -> Self {
        Self { current: value, target: value, step: 0.0, remaining: 0 }
    }

    /// Starts moving to `target`, reaching it after exactly `frames` calls to [`Ramp::next`].
    pub fn set_target(&mut self, target: f32, frames: u32) {
        if frames == 0 {
            self.current = target;
            self.target = target;
            self.step = 0.0;
            self.remaining = 0;
        } else {
            self.target = target;
            self.step = (target - self.current) / frames as f32;
            self.remaining = frames;
        }
    }

    /// Value for the next frame.
    pub fn next(&mut self) -> f32 {
        if self.remaining == 0 {
            return self.current;
        }
        self.remaining -= 1;
        if self.remaining == 0 {
            self.current = self.target;
        } else {
            self.current += self.step;
        }
        self.current
    }

    /// Current value without advancing.
    pub fn value(&self) -> f32 {
        self.current
    }

    /// True when the target has been reached.
    pub fn is_idle(&self) -> bool {
        self.remaining == 0
    }
}
```

`pan.rs`:

```rust
//! Pan law of the v0.11.0 mixer: W3C Web Audio `StereoPannerNode` (§6.3.3), with the optional
//! √2 compensation for mono sources.

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, SQRT_2};

/// Gains for a stereo input: `outL = l_from_l·L + l_from_r·R`, `outR = r_from_r·R + r_from_l·L`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BalanceGains {
    /// Left output from left input.
    pub l_from_l: f32,
    /// Left output from right input.
    pub l_from_r: f32,
    /// Right output from right input.
    pub r_from_r: f32,
    /// Right output from left input.
    pub r_from_l: f32,
}

/// Left and right gains placing a mono source at `pan` (−1 left … +1 right).
pub fn mono_gains(pan: f32, compensate: bool) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0);
    if pan == 0.0 {
        return if compensate { (1.0, 1.0) } else { (FRAC_1_SQRT_2, FRAC_1_SQRT_2) };
    }
    let x = (pan + 1.0) * 0.5;
    let (sin, cos) = (x * FRAC_PI_2).sin_cos();
    let k = if compensate { SQRT_2 } else { 1.0 };
    (cos * k, sin * k)
}

/// Balance gains for a stereo source; exactly the identity at `pan == 0`.
pub fn balance_gains(pan: f32) -> BalanceGains {
    let pan = pan.clamp(-1.0, 1.0);
    if pan == 0.0 {
        return BalanceGains { l_from_l: 1.0, l_from_r: 0.0, r_from_r: 1.0, r_from_l: 0.0 };
    }
    if pan < 0.0 {
        let (sin, cos) = ((pan + 1.0) * FRAC_PI_2).sin_cos();
        BalanceGains { l_from_l: 1.0, l_from_r: cos, r_from_r: sin, r_from_l: 0.0 }
    } else {
        let (sin, cos) = (pan * FRAC_PI_2).sin_cos();
        BalanceGains { l_from_l: cos, l_from_r: 0.0, r_from_r: 1.0, r_from_l: sin }
    }
}

/// Applies balance gains in place to a stereo pair.
pub fn apply_balance(l: &mut [f32], r: &mut [f32], g: &BalanceGains) {
    for (a, b) in l.iter_mut().zip(r.iter_mut()) {
        let (x, y) = (*a, *b);
        *a = x * g.l_from_l + y * g.l_from_r;
        *b = y * g.r_from_r + x * g.r_from_l;
    }
}
```

`crossfade.rs`:

```rust
//! Block-independent crossfades between an old and a new signal.

/// Gain curve of a crossfade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FadeShape {
    /// Gains sum to 1: right for two versions of the same (correlated) signal.
    Linear,
    /// Squared gains sum to 1: right for unrelated signals.
    EqualPower,
}

/// A crossfade of fixed length, advanced one frame at a time.
#[derive(Debug, Clone, Copy)]
pub struct Crossfade {
    shape: FadeShape,
    length: u32,
    position: u32,
}

impl Crossfade {
    /// A fade over `frames` frames.
    pub fn new(shape: FadeShape, frames: u32) -> Self {
        Self { shape, length: frames, position: 0 }
    }

    /// `(old, new)` gains for the next frame; ends at `(0, 1)`.
    pub fn next(&mut self) -> (f32, f32) {
        if self.position >= self.length {
            return (0.0, 1.0);
        }
        self.position += 1;
        let t = self.position as f32 / self.length as f32;
        match self.shape {
            FadeShape::Linear => (1.0 - t, t),
            FadeShape::EqualPower => {
                let (sin, cos) = (t * std::f32::consts::FRAC_PI_2).sin_cos();
                (cos, sin)
            }
        }
    }

    /// True once every frame of the fade has been produced.
    pub fn is_done(&self) -> bool {
        self.position >= self.length
    }
}
```

`delay.rs`:

```rust
//! Fixed sample delay used for latency compensation and the limiter's lookahead.

/// A delay of a fixed number of frames for one channel.
#[derive(Debug, Clone)]
pub struct DelayLine {
    buffer: Vec<f32>,
    position: usize,
}

impl DelayLine {
    /// A delay of `frames` frames (zero is a passthrough).
    pub fn new(frames: usize) -> Self {
        Self { buffer: vec![0.0; frames], position: 0 }
    }

    /// Delay in frames.
    pub fn delay(&self) -> usize {
        self.buffer.len()
    }

    /// Pushes one sample and returns the one from `delay` frames ago.
    pub fn process_sample(&mut self, input: f32) -> f32 {
        if self.buffer.is_empty() {
            return input;
        }
        let output = self.buffer[self.position];
        self.buffer[self.position] = input;
        self.position += 1;
        if self.position == self.buffer.len() {
            self.position = 0;
        }
        output
    }

    /// Delays a block in place.
    pub fn process(&mut self, block: &mut [f32]) {
        for sample in block {
            *sample = self.process_sample(*sample);
        }
    }

    /// Clears the delayed signal.
    pub fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.position = 0;
    }
}
```

`effect.rs`:

```rust
//! The effect interface shared by the engine and (later) the plugins.

/// Which channel layouts an effect accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelSupport {
    /// Runs on one or two channels.
    Either,
    /// One channel only; on a stereo signal the engine runs two copies.
    MonoOnly,
    /// Two channels only; a mono signal is duplicated to L/R before it.
    StereoOnly,
}

/// A real-time audio effect. `process` must not allocate, lock or block.
pub trait AudioEffect: Send {
    /// Accepted channel layouts.
    fn channel_support(&self) -> ChannelSupport;

    /// Latency in frames that the engine compensates on the other stems.
    fn latency(&self) -> u32 {
        0
    }

    /// Clears internal state (called on seek).
    fn reset(&mut self);

    /// Processes one block in place; all channel slices have the same length.
    fn process(&mut self, channels: &mut [&mut [f32]]);
}
```

`effects.rs`:

```rust
//! Small built-in effects: a gain and a low-pass filter (used by tests and the stress benchmark).

use infamous_units::{Db, Hz, SampleRate};

use crate::effect::{AudioEffect, ChannelSupport};

/// A fixed gain.
#[derive(Debug, Clone)]
pub struct GainEffect {
    gain: f32,
}

impl GainEffect {
    /// A gain of `level`.
    pub fn new(level: Db) -> Self {
        Self { gain: level.to_linear() }
    }
}

impl AudioEffect for GainEffect {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {}

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        for channel in channels.iter_mut() {
            for sample in channel.iter_mut() {
                *sample *= self.gain;
            }
        }
    }
}

/// A second-order low-pass filter (RBJ cookbook), up to two channels.
#[derive(Debug, Clone)]
pub struct LowPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl LowPass {
    /// A low-pass at `cutoff` with quality `q`.
    pub fn new(cutoff: Hz, q: f32, rate: SampleRate) -> Self {
        let w0 = 2.0 * std::f32::consts::PI * cutoff.0 / rate.0 as f32;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 - cos) / 2.0 / a0,
            b1: (1.0 - cos) / a0,
            b2: (1.0 - cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            z1: [0.0; 2],
            z2: [0.0; 2],
        }
    }
}

impl AudioEffect for LowPass {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        for (c, channel) in channels.iter_mut().enumerate().take(2) {
            for sample in channel.iter_mut() {
                let x = *sample;
                let y = self.b0 * x + self.z1[c];
                self.z1[c] = self.b1 * x - self.a1 * y + self.z2[c];
                self.z2[c] = self.b2 * x - self.a2 * y;
                *sample = y;
            }
        }
    }
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-dsp`
Expected: PASS (all tests above).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/dsp
git commit -m "feat(dsp): add ramps, pan law, crossfade, delay line and the effect trait"
```

---

---
### Task 3: `dsp` true-peak measurement, safety limiter and loudness

**Files:**
- Create: `crates/dsp/src/true_peak.rs`, `crates/dsp/src/limiter.rs`, `crates/dsp/src/loudness.rs`
- Modify: `crates/dsp/src/lib.rs`, `crates/dsp/Cargo.toml`, root `Cargo.toml` (`ebur128`)

**Interfaces:**
- Consumes: `Ramp`, `DelayLine` (Task 2), `Db`, `SampleRate`.
- Produces:
  - `TruePeakDetector::new(channels: usize)`, `prime(&mut self, frame: &[f32])`,
    `push(&mut self, frame: &[f32]) -> f32` (peak around the frame pushed `TRUE_PEAK_LATENCY`
    frames ago), `reset(&mut self)`; `pub const TRUE_PEAK_LATENCY: usize = 10`.
  - `TruePeakMeter::new(channels)`, `push_planar(&mut self, &[&[f32]])`, `finish(&mut self) -> f32`;
    `true_peak(channels: &[&[f32]]) -> f32` (linear, 4× oversampled).
  - `TruePeakLimiter::new(SampleRate, channels: usize, ceiling: Db, lookahead_ms: f32, release_ms: f32)`,
    `latency(&self) -> u32`, `set_enabled(&mut self, bool)`, `reset(&mut self)`,
    `process(&mut self, &mut [&mut [f32]])`.
  - `LoudnessMeter::new(SampleRate, channels: u32) -> Result<Self, String>`,
    `push_planar(&mut self, &[&[f32]]) -> Result<(), String>`, `integrated(&self) -> Option<f64>`.
  - `FinalizeMode::{Loudness, Peak}`;
    `finalize_gain(mode, lufs: Option<f64>, true_peak: f64, target_lufs: f64, ceiling_db: f64) -> f64`.

- [ ] **Step 1: Write the failing tests**

Add to `crates/dsp/src/lib.rs`: `mod true_peak; mod limiter; mod loudness;` and
`pub use true_peak::{true_peak, TruePeakDetector, TruePeakMeter, TRUE_PEAK_LATENCY};`
`pub use limiter::TruePeakLimiter;`
`pub use loudness::{finalize_gain, FinalizeMode, LoudnessMeter};`. Add
`ebur128 = "0.1"` (resolved per the Global Constraints) to the root `[workspace.dependencies]`
and `ebur128.workspace = true` to `crates/dsp/Cargo.toml`.

`true_peak.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq_over_rate: f64, phase: f64, amp: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| (amp * (2.0 * std::f64::consts::PI * freq_over_rate * n as f64 + phase).sin()) as f32)
            .collect()
    }

    #[test]
    fn inter_sample_peak_is_found() {
        // fs/4 with a pi/4 phase: every sample is +-0.7071 but the waveform peaks at 1.0.
        let x = sine(0.25, std::f64::consts::FRAC_PI_4, 1.0, 4_800);
        let sample_peak = x.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((sample_peak - 0.7071).abs() < 1e-3);
        let tp = true_peak(&[&x]);
        assert!(tp > 0.98 && tp < 1.02, "true peak {tp}");
    }

    #[test]
    fn silence_has_no_peak() {
        let x = vec![0.0_f32; 1_000];
        assert_eq!(true_peak(&[&x, &x]), 0.0);
    }

    #[test]
    fn meter_matches_the_one_shot_helper_across_blocks() {
        let x = sine(0.031, 0.3, 0.8, 3_000);
        let mut m = TruePeakMeter::new(1);
        m.push_planar(&[&x[..1_234]]);
        m.push_planar(&[&x[1_234..]]);
        assert!((m.finish() - true_peak(&[&x])).abs() < 1e-6);
    }
}
```

`limiter.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::true_peak::true_peak;

    fn noise(frames: usize, amp: f32, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..frames)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    fn run(limiter: &mut TruePeakLimiter, l: &mut [f32], r: &mut [f32]) {
        limiter.process(&mut [l, r]);
    }

    #[test]
    fn output_never_exceeds_the_ceiling() {
        let mut l = noise(24_000, 3.0, 12345);
        let mut r = noise(24_000, 3.0, 54321);
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        run(&mut lim, &mut l, &mut r);
        let ceiling = Db(-1.0).to_linear();
        // Skip the initial latency; allow 0.2 dB for gain variation between samples.
        let skip = lim.latency() as usize;
        let tp = true_peak(&[&l[skip..], &r[skip..]]);
        assert!(tp <= ceiling * 1.023, "true peak {tp} above {ceiling}");
    }

    #[test]
    fn quiet_signals_pass_unchanged_but_delayed() {
        let input = noise(2_000, 0.1, 7);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        let d = lim.latency() as usize;
        run(&mut lim, &mut l, &mut r);
        assert_eq!(&l[d..], &input[..input.len() - d]);
        assert_eq!(l, r);
    }

    #[test]
    fn disabled_limiter_only_delays() {
        let input = noise(4_000, 3.0, 99);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        lim.set_enabled(false);
        let d = lim.latency() as usize;
        // The enable ramp (5 ms = 240 frames) must finish before the comparison window.
        run(&mut lim, &mut l, &mut r);
        let from = d + 1_000;
        assert_eq!(&l[from..], &input[from - d..input.len() - d]);
    }

    #[test]
    fn silence_stays_silent() {
        let (mut l, mut r) = (vec![0.0_f32; 1_000], vec![0.0_f32; 1_000]);
        let mut lim = TruePeakLimiter::new(SampleRate(44_100), 2, Db(-1.0), 1.0, 100.0);
        run(&mut lim, &mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = noise(3_000, 2.0, 4242);
        let render = |block: usize| {
            let mut out = input.clone();
            let mut lim = TruePeakLimiter::new(SampleRate(48_000), 1, Db(-3.0), 1.0, 50.0);
            for chunk in out.chunks_mut(block) {
                lim.process(&mut [chunk]);
            }
            out
        };
        assert_eq!(render(64), render(1_000));
        assert_eq!(render(64), render(3_000));
    }
}
```

`loudness.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| amp * (2.0 * std::f32::consts::PI * 997.0 * n as f32 / 48_000.0).sin())
            .collect()
    }

    #[test]
    fn a_stereo_tone_measures_close_to_its_level() {
        let x = tone(0.1, 96_000);
        let mut m = LoudnessMeter::new(SampleRate(48_000), 2).unwrap();
        m.push_planar(&[&x, &x]).unwrap();
        let lufs = m.integrated().unwrap();
        assert!((lufs + 20.0).abs() < 0.15, "lufs {lufs}");
    }

    #[test]
    fn digital_silence_has_no_loudness() {
        let x = vec![0.0_f32; 96_000];
        let mut m = LoudnessMeter::new(SampleRate(48_000), 2).unwrap();
        m.push_planar(&[&x, &x]).unwrap();
        assert_eq!(m.integrated(), None);
    }

    #[test]
    fn loudness_mode_gains_to_the_target() {
        let g = finalize_gain(FinalizeMode::Loudness, Some(-30.0), 0.01, -23.0, -1.0);
        assert!((g - 10.0_f64.powf(7.0 / 20.0)).abs() < 1e-9);
    }

    #[test]
    fn the_ceiling_clamps_after_the_loudness_gain() {
        // +7 dB would put a 0.8 peak (-1.94 dBFS) at +5.06 dBFS; the ceiling pulls it back.
        let g = finalize_gain(FinalizeMode::Loudness, Some(-30.0), 0.8, -23.0, -1.0);
        let final_peak_db = 20.0 * (0.8 * g).log10();
        assert!((final_peak_db + 1.0).abs() < 1e-9);
    }

    #[test]
    fn peak_mode_never_boosts() {
        assert_eq!(finalize_gain(FinalizeMode::Peak, Some(-40.0), 0.1, -23.0, -1.0), 1.0);
        let g = finalize_gain(FinalizeMode::Peak, None, 2.0, -23.0, -1.0);
        assert!((20.0 * (2.0 * g).log10() + 1.0).abs() < 1e-9);
    }

    #[test]
    fn unmeasurable_loudness_skips_the_gain_step_only() {
        assert_eq!(finalize_gain(FinalizeMode::Loudness, None, 0.5, -23.0, -1.0), 1.0);
        assert_eq!(finalize_gain(FinalizeMode::Loudness, None, 0.0, -23.0, -1.0), 1.0);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-dsp`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`true_peak.rs`:

```rust
//! True-peak (inter-sample peak) measurement with 4× oversampling.
//!
//! The interpolation filter is the Kaiser-windowed sinc (β = 5, 81 taps) that `scipy`'s
//! `resample_poly(x, 4, 1)` uses, so results agree with the v0.11.0 reference.

use std::f64::consts::PI;

const UP: usize = 4;
const HALF: usize = 40;
const TAPS: usize = 2 * HALF + 1;
const PHASE_TAPS: usize = TAPS.div_ceil(UP);

/// Frames between a pushed frame and the instant the detector's estimate refers to.
pub const TRUE_PEAK_LATENCY: usize = HALF / UP;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..64 {
        term *= q / (f64::from(k) * f64::from(k));
        sum += term;
        if term < 1e-18 * sum {
            break;
        }
    }
    sum
}

fn design() -> [[f32; PHASE_TAPS]; UP] {
    let beta = 5.0;
    let norm = bessel_i0(beta);
    let mut h = [0.0_f64; TAPS];
    for (n, tap) in h.iter_mut().enumerate() {
        let m = n as f64 - HALF as f64;
        let sinc = if m == 0.0 { 1.0 } else { (PI * m / UP as f64).sin() / (PI * m / UP as f64) };
        let r = m / HALF as f64;
        *tap = sinc * bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / norm;
    }
    let scale = UP as f64 / h.iter().sum::<f64>();
    let mut phases = [[0.0_f32; PHASE_TAPS]; UP];
    for (p, phase) in phases.iter_mut().enumerate() {
        for (k, tap) in phase.iter_mut().enumerate() {
            let index = UP * k + p;
            if index < TAPS {
                *tap = (h[index] * scale) as f32;
            }
        }
    }
    phases
}

/// Streaming 4× oversampled peak detector for up to a few channels.
#[derive(Debug, Clone)]
pub struct TruePeakDetector {
    phases: [[f32; PHASE_TAPS]; UP],
    history: Vec<[f32; PHASE_TAPS]>,
}

impl TruePeakDetector {
    /// A detector for `channels` channels, history cleared.
    pub fn new(channels: usize) -> Self {
        Self { phases: design(), history: vec![[0.0; PHASE_TAPS]; channels] }
    }

    /// Fills the history with `frame` (edge padding, as `padtype="edge"` does).
    pub fn prime(&mut self, frame: &[f32]) {
        for (hist, sample) in self.history.iter_mut().zip(frame) {
            *hist = [*sample; PHASE_TAPS];
        }
    }

    /// Clears the history to silence.
    pub fn reset(&mut self) {
        for hist in &mut self.history {
            *hist = [0.0; PHASE_TAPS];
        }
    }

    /// Pushes one frame; returns the largest absolute oversampled value in the interval that
    /// starts [`TRUE_PEAK_LATENCY`] frames before the pushed frame.
    pub fn push(&mut self, frame: &[f32]) -> f32 {
        let mut peak = 0.0_f32;
        for (hist, sample) in self.history.iter_mut().zip(frame) {
            hist.rotate_right(1);
            hist[0] = *sample;
            for phase in &self.phases {
                let y: f32 = phase.iter().zip(hist.iter()).map(|(h, x)| h * x).sum();
                peak = peak.max(y.abs());
            }
        }
        peak
    }
}

/// Accumulates the true peak of a whole signal delivered in planar blocks.
#[derive(Debug, Clone)]
pub struct TruePeakMeter {
    detector: TruePeakDetector,
    peak: f32,
    last: Vec<f32>,
    started: bool,
}

impl TruePeakMeter {
    /// A meter for `channels` channels.
    pub fn new(channels: usize) -> Self {
        Self { detector: TruePeakDetector::new(channels), peak: 0.0, last: vec![0.0; channels], started: false }
    }

    /// Adds a planar block (one slice per channel, equal lengths).
    pub fn push_planar(&mut self, channels: &[&[f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        for i in 0..frames {
            for (c, channel) in channels.iter().enumerate() {
                self.last[c] = channel[i];
            }
            if !self.started {
                self.detector.prime(&self.last);
                self.started = true;
            }
            self.peak = self.peak.max(self.detector.push(&self.last));
        }
    }

    /// Flushes the filter tail and returns the linear true peak.
    pub fn finish(&mut self) -> f32 {
        if self.started {
            for _ in 0..TRUE_PEAK_LATENCY {
                self.peak = self.peak.max(self.detector.push(&self.last));
            }
        }
        self.peak
    }
}

/// Linear true peak of planar channels (0.0 for empty input).
pub fn true_peak(channels: &[&[f32]]) -> f32 {
    let mut meter = TruePeakMeter::new(channels.len());
    meter.push_planar(channels);
    meter.finish()
}
```

`limiter.rs`:

```rust
//! A transparent look-ahead true-peak limiter used as the master safety stage.
//!
//! Per frame: the true-peak estimate gives the gain `needed` to stay under the ceiling; a sliding
//! minimum over the look-ahead window and a moving average over the same window turn that into a
//! smooth attack that is provably ≤ `needed` for every sample; a one-pole release slews the gain
//! back up. The audio is delayed by the same look-ahead, so the gain meets the audio it was
//! computed for. Disabling ramps the gain reduction away but keeps the delay constant.

use infamous_units::{Db, SampleRate};

use crate::delay::DelayLine;
use crate::ramp::Ramp;
use crate::true_peak::{TruePeakDetector, TRUE_PEAK_LATENCY};

const ENABLE_RAMP_MS: f32 = 5.0;

/// Look-ahead true-peak limiter for up to two linked channels.
#[derive(Debug, Clone)]
pub struct TruePeakLimiter {
    channels: usize,
    ceiling: f32,
    look: usize,
    release_coef: f32,
    detector: TruePeakDetector,
    audio: Vec<DelayLine>,
    needed: Vec<f32>,
    needed_pos: usize,
    mins: Vec<f32>,
    mins_pos: usize,
    mins_sum: f64,
    gain_prev: f32,
    depth: Ramp,
    ramp_frames: u32,
}

impl TruePeakLimiter {
    /// A limiter with the given ceiling, look-ahead and release time.
    pub fn new(rate: SampleRate, channels: usize, ceiling: Db, lookahead_ms: f32, release_ms: f32) -> Self {
        let sr = rate.0 as f32;
        let look = ((lookahead_ms * sr / 1_000.0).round() as usize).max(1);
        let release_frames = (release_ms * sr / 1_000.0).max(1.0);
        Self {
            channels: channels.clamp(1, 2),
            ceiling: ceiling.to_linear(),
            look,
            release_coef: 1.0 - (-1.0 / release_frames).exp(),
            detector: TruePeakDetector::new(channels.clamp(1, 2)),
            audio: (0..channels.clamp(1, 2)).map(|_| DelayLine::new(look + TRUE_PEAK_LATENCY - 1)).collect(),
            needed: vec![1.0; look],
            needed_pos: 0,
            mins: vec![1.0; look],
            mins_pos: 0,
            mins_sum: look as f64,
            gain_prev: 1.0,
            depth: Ramp::new(1.0),
            ramp_frames: (ENABLE_RAMP_MS * sr / 1_000.0).round() as u32,
        }
    }

    /// Delay in frames that the limiter adds (constant, also when disabled).
    pub fn latency(&self) -> u32 {
        (self.look + TRUE_PEAK_LATENCY - 1) as u32
    }

    /// Ramps the gain reduction in (true) or out (false) over about 5 ms.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.depth.set_target(if enabled { 1.0 } else { 0.0 }, self.ramp_frames);
    }

    /// Clears all internal state.
    pub fn reset(&mut self) {
        self.detector.reset();
        for line in &mut self.audio {
            line.reset();
        }
        self.needed.fill(1.0);
        self.mins.fill(1.0);
        self.mins_sum = self.look as f64;
        self.gain_prev = 1.0;
    }

    /// Limits a block in place (channel slices have equal length).
    pub fn process(&mut self, channels: &mut [&mut [f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        let n = self.channels.min(channels.len());
        for i in 0..frames {
            let mut frame = [0.0_f32; 2];
            for c in 0..n {
                frame[c] = channels[c][i];
            }
            let estimate = self.detector.push(&frame[..n]);
            let need = if estimate > self.ceiling { self.ceiling / estimate } else { 1.0 };
            self.needed[self.needed_pos] = need;
            self.needed_pos = (self.needed_pos + 1) % self.look;
            let minimum = self.needed.iter().copied().fold(1.0_f32, f32::min);

            self.mins_sum += f64::from(minimum) - f64::from(self.mins[self.mins_pos]);
            self.mins[self.mins_pos] = minimum;
            self.mins_pos = (self.mins_pos + 1) % self.look;
            let average = (self.mins_sum / self.look as f64) as f32;

            let released = self.gain_prev + (1.0 - self.gain_prev) * self.release_coef;
            let gain = average.min(released).min(1.0);
            self.gain_prev = gain;

            let effective = 1.0 + self.depth.next() * (gain - 1.0);
            for c in 0..n {
                channels[c][i] = self.audio[c].process_sample(channels[c][i]) * effective;
            }
        }
    }
}
```

`loudness.rs`:

```rust
//! Integrated loudness (ITU-R BS.1770-4 / EBU R128) and the export finalise gain.

use ebur128::{EbuR128, Mode};
use infamous_units::SampleRate;

/// Streaming integrated-loudness meter.
pub struct LoudnessMeter {
    inner: EbuR128,
}

impl LoudnessMeter {
    /// A meter for `channels` channels at `rate`.
    pub fn new(rate: SampleRate, channels: u32) -> Result<Self, String> {
        EbuR128::new(channels, rate.0, Mode::I)
            .map(|inner| Self { inner })
            .map_err(|e| e.to_string())
    }

    /// Adds a planar block.
    pub fn push_planar(&mut self, channels: &[&[f32]]) -> Result<(), String> {
        self.inner.add_frames_planar_f32(channels).map_err(|e| e.to_string())
    }

    /// Gated integrated loudness in LUFS, or `None` when nothing is loud enough to measure.
    pub fn integrated(&self) -> Option<f64> {
        self.inner.loudness_global().ok().filter(|v| v.is_finite())
    }
}

/// How an export is finalised (setting `mix_render_mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalizeMode {
    /// Gain to the loudness target, then down-only to the true-peak ceiling.
    Loudness,
    /// Down-only to the true-peak ceiling.
    Peak,
}

/// The single static gain that finalises a mix, as v0.11.0's `finalize_mix_bus` did.
///
/// `true_peak` is the linear true peak of the un-gained mix; `ceiling_db` the true-peak ceiling.
pub fn finalize_gain(mode: FinalizeMode, lufs: Option<f64>, true_peak: f64, target_lufs: f64, ceiling_db: f64) -> f64 {
    let mut gain = 1.0;
    if mode == FinalizeMode::Loudness {
        if let Some(measured) = lufs {
            gain = 10.0_f64.powf((target_lufs - measured) / 20.0);
        }
    }
    let peak = true_peak * gain;
    if peak > 0.0 {
        let peak_db = 20.0 * peak.log10();
        if peak_db > ceiling_db {
            gain *= 10.0_f64.powf((ceiling_db - peak_db) / 20.0);
        }
    }
    gain
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-dsp`
Expected: PASS. If `output_never_exceeds_the_ceiling` fails by a hair, print the measured true
peak: a failure above `ceiling × 1.04` means a bug in the min/average windowing (re-check that
`needed`, `mins` and the audio delay use the same `look`); a failure inside that band is a
tolerance question and must be reported, not silently widened.

- [ ] **Step 5: Lint, licence check and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean (stop and report if `ebur128` brings a licence that is not allowed).

```bash
git add Cargo.toml Cargo.lock crates/dsp
git commit -m "feat(dsp): add true-peak measurement, safety limiter and loudness"
```

---
