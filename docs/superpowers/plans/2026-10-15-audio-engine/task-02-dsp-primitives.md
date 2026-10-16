# Task 2 — `dsp` primitives: ramps, pan law, crossfade, delay, effect trait

> This is Task 2. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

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
    #[allow(clippy::should_implement_trait)] // a ramp never ends, so it is not an `Iterator`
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
    #[allow(clippy::should_implement_trait)] // yields `(0, 1)` forever, so it is not an `Iterator`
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
