# Task 3 — `beat-smoothing`: crate, trait, calibration, Every beat, Moving line, the shared suite

> Task 3 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1, 2, 9 · **Shared files:** **B**, root `Cargo.toml`, `xtask/src/arch.rs`

A new pure crate (spec section 4, L4): beat times (seconds, as `f64`) over beat index in, smoothed
times out, by one of seven methods behind one trait. This task builds the frame every method plugs
into — the trait, the method enum, the σ calibration, the two simplest methods and **one shared test
suite** that Tasks 4–8 extend with a line each.

**Files:**
- Create: `crates/beat-smoothing/Cargo.toml`, `src/lib.rs`, `src/calibrate.rs`, `src/every_beat.rs`, `src/moving_line.rs`, `tests/suite.rs`, `tests/common/mod.rs`
- Modify: root `Cargo.toml` (member, `infamous-beat-smoothing` in `[workspace.dependencies]`)
- Modify: `xtask/src/arch.rs` (the crate's layer: depends on no crate of ours; `application` and `mir` may use it — add a test like the existing `units_is_the_bottom_layer`)

**Interfaces** (`infamous_beat_smoothing`):
- `pub enum Method { Spline, WhittakerEilers, Lowess, SavitzkyGolay, Kalman, MovingLine, EveryBeat }` — `Copy, Debug, PartialEq, Eq, Hash`, `Method::ALL: [Method; 7]`
- `pub trait BeatSmoother { fn smooth(&self, times: &[f64], weights: &[f64], sigma: f64) -> Result<Vec<f64>, SmoothError>; }`
  — `weights.len() == times.len()`, 1.0 = normal, small = doubtful (suspect); methods without
  weights ignore them; `sigma` = jitter tolerance in seconds
- `pub fn smoother(method: Method) -> Box<dyn BeatSmoother + Send + Sync>` — Tasks 4–8 replace their
  `unimplemented` arm (this task returns `EveryBeat` for them with a `// Task N` comment — the shared
  suite marks those methods as pending, see below)
- `pub fn smooth(method: Method, times: &[f64], weights: &[f64], sigma: f64) -> Result<Vec<f64>, SmoothError>` — checks the input, runs the method, then **enforces strictly increasing output** (`make_increasing`)
- `SmoothError::{TooFewBeats(usize), NotIncreasing, NotFinite, LengthMismatch, Failed(String)}`
- `pub const MIN_BEATS: usize = 4`
- `calibrate::rms(a: &[f64], b: &[f64]) -> f64`; `calibrate::bisect(lo: f64, hi: f64, target: f64, steps: usize, f: impl FnMut(f64) -> f64) -> f64` (for a knob whose RMS grows with it); `calibrate::best_odd_window(times, sigma, max, fit: impl Fn(usize) -> Vec<f64>) -> usize`
- `make_increasing(v: &mut [f64])` — each value at least `prev + 1e-6`

- [ ] **Step 1: Write the failing tests**

`tests/common/mod.rs` — synthetic beats and the golden reader:

```rust
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

/// 200 beats drifting 118 → 127 BPM; the true curve and the same with ±12 ms jitter.
pub fn drift(seed: u64) -> (Vec<f64>, Vec<f64>) {
    let n = 200;
    let mut t = vec![0.5_f64];
    for i in 1..n {
        let bpm = 118.0 + 9.0 * (i - 1) as f64 / (n - 1) as f64;
        t.push(t[i - 1] + 60.0 / bpm);
    }
    let noisy = t.iter().enumerate().map(|(i, x)| x + 0.012 * gauss(seed, i)).collect();
    (t, noisy)
}

/// The jittered drift with three slips (120 ms late) at 50, 120 and 170.
pub fn slips(seed: u64) -> (Vec<f64>, Vec<f64>) {
    let (truth, mut noisy) = drift(seed);
    for i in [50, 120, 170] {
        noisy[i] += 0.12;
    }
    (truth, noisy)
}

/// A deterministic standard-normal sample (Box–Muller over an xorshift).
pub fn gauss(seed: u64, i: usize) -> f64 {
    let mut x = seed ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as f64 / (1_u64 << 53) as f64
    };
    let (u1, u2) = (next().max(1e-12), next());
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

pub fn max_abs(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
}

pub fn golden(name: &str) -> Option<(Vec<f64>, Vec<f64>)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(format!("{name}.smooth.json"));
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let f = |k: &str| v[k].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    Some((f("times"), f("smoothed")))
}
```

`tests/suite.rs` — every method through the same checks:

```rust
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use infamous_beat_smoothing::{MIN_BEATS, Method, SmoothError, smooth};

/// What each method must achieve on the synthetic drift (max error to the true curve, seconds)
/// and whether it must resist slips. Tasks 4–8 move their method from `PENDING` into `CASES`.
const CASES: &[(Method, f64, bool)] = &[
    (Method::MovingLine, 0.012, false),
    (Method::EveryBeat, 0.05, false),
];
const PENDING: &[Method] = &[Method::Spline, Method::WhittakerEilers, Method::Lowess, Method::SavitzkyGolay, Method::Kalman];

const SIGMA: f64 = 0.012;

fn ones(n: usize) -> Vec<f64> {
    vec![1.0; n]
}

#[test]
fn every_method_is_either_tested_or_pending() {
    for m in Method::ALL {
        assert!(CASES.iter().any(|c| c.0 == m) || PENDING.contains(&m), "{m:?} is in neither list");
    }
}

#[test]
fn every_method_recovers_the_drift() {
    for &(method, limit, _) in CASES {
        let (truth, noisy) = drift(1);
        let out = smooth(method, &noisy, &ones(noisy.len()), SIGMA).unwrap();
        let err = max_abs(&out[5..195], &truth[5..195]); // edges are judged by their own tests
        assert!(err <= limit, "{method:?}: {err}");
    }
}

#[test]
fn robust_methods_are_not_bent_by_a_slip() {
    for &(method, _, robust) in CASES {
        if !robust { continue; }
        let (truth, noisy) = slips(2);
        let out = smooth(method, &noisy, &ones(noisy.len()), SIGMA).unwrap();
        for i in [49, 51, 119, 121, 169, 171] {
            assert!((out[i] - truth[i]).abs() <= 0.02, "{method:?} beat {i}: {}", out[i] - truth[i]);
        }
    }
}

#[test]
fn every_output_is_strictly_increasing_and_as_long_as_the_input() {
    for &(method, _, _) in CASES {
        let (_, noisy) = slips(3);
        let out = smooth(method, &noisy, &ones(noisy.len()), SIGMA).unwrap();
        assert_eq!(out.len(), noisy.len());
        assert!(out.windows(2).all(|w| w[0] < w[1]), "{method:?}");
    }
}

#[test]
fn every_method_is_deterministic() {
    for &(method, _, _) in CASES {
        let (_, noisy) = drift(4);
        let a = smooth(method, &noisy, &ones(noisy.len()), SIGMA).unwrap();
        let b = smooth(method, &noisy, &ones(noisy.len()), SIGMA).unwrap();
        assert_eq!(a, b, "{method:?}");
    }
}

#[test]
fn bad_input_is_refused_by_every_method() {
    for m in Method::ALL {
        assert_eq!(smooth(m, &[0.0, 1.0, 2.0], &ones(3), SIGMA), Err(SmoothError::TooFewBeats(3)));
        assert_eq!(smooth(m, &[0.0, 1.0, 1.0, 2.0], &ones(4), SIGMA), Err(SmoothError::NotIncreasing));
        assert_eq!(smooth(m, &[0.0, 1.0, f64::NAN, 2.0], &ones(4), SIGMA), Err(SmoothError::NotFinite));
        assert_eq!(smooth(m, &[0.0, 1.0, 2.0, 3.0], &ones(3), SIGMA), Err(SmoothError::LengthMismatch));
    }
    let _ = MIN_BEATS;
}

#[test]
fn a_twenty_thousand_beat_rehearsal_is_smoothed_in_under_a_second() {
    let mut t = vec![0.0_f64];
    for i in 1..20_000 {
        t.push(t[i - 1] + 0.5 + 0.004 * gauss(9, i));
    }
    for &(method, _, _) in CASES {
        let start = std::time::Instant::now();
        smooth(method, &t, &ones(t.len()), SIGMA).unwrap();
        assert!(start.elapsed().as_secs_f64() < 1.0, "{method:?}: {:?}", start.elapsed());
    }
}
```

Unit tests in `src/calibrate.rs` (`bisect` finds `sqrt(2)` for `f(x) = x²` with target 2;
`make_increasing` lifts equal and falling neighbours by 1e-6) and in `src/moving_line.rs`
(a straight line is returned unchanged; the window grows with σ).

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-beat-smoothing`
Expected: FAIL — the crate does not exist yet.

- [ ] **Step 3: Implement**

`Cargo.toml`: name `infamous-beat-smoothing`, workspace edition/lints; deps `thiserror`; dev-deps
`serde_json`. (Tasks 4 and 6 add `splinefit` and `lowess`.)

`src/lib.rs`:

```rust
//! Smoothing detected beat times: removes tracker jitter, keeps the band's drift (spec section 4).
//!
//! Pure: no I/O, no logging, no crate of this workspace.

mod calibrate;
mod every_beat;
mod moving_line;

pub use calibrate::{best_odd_window, bisect, make_increasing, rms};

/// At least this many beats are needed.
pub const MIN_BEATS: usize = 4;

/// The smoothing methods (spec L4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    /// FITPACK smoothing spline, the v0.11.0 curve.
    Spline,
    /// Penalised least squares, second differences, weights.
    WhittakerEilers,
    /// Robust local regression.
    Lowess,
    /// Local quadratic fit.
    SavitzkyGolay,
    /// Constant-tempo Kalman filter with an RTS smoother.
    Kalman,
    /// Least-squares line over the neighbours.
    MovingLine,
    /// No smoothing.
    EveryBeat,
}

impl Method {
    /// Every method, in the order the UI lists them.
    pub const ALL: [Method; 7] = [Self::Spline, Self::WhittakerEilers, Self::Lowess, Self::SavitzkyGolay, Self::Kalman, Self::MovingLine, Self::EveryBeat];
}

/// Why smoothing failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SmoothError {
    /// Fewer than [`MIN_BEATS`].
    #[error("{0} beats are too few to smooth")]
    TooFewBeats(usize),
    /// The beats are not strictly increasing.
    #[error("the beats are not in order")]
    NotIncreasing,
    /// A time or weight is not finite.
    #[error("a beat time or weight is not a finite number")]
    NotFinite,
    /// `weights` and `times` differ in length.
    #[error("there must be one weight per beat")]
    LengthMismatch,
    /// The method itself failed.
    #[error("{0}")]
    Failed(String),
}

/// One smoothing method.
pub trait BeatSmoother {
    /// Smoothed times, one per input time.
    fn smooth(&self, times: &[f64], weights: &[f64], sigma: f64) -> Result<Vec<f64>, SmoothError>;
}

/// The smoother of `method`.
pub fn smoother(method: Method) -> Box<dyn BeatSmoother + Send + Sync> {
    match method {
        Method::EveryBeat => Box::new(every_beat::EveryBeat),
        Method::MovingLine => Box::new(moving_line::MovingLine),
        // Task 4 (Spline), 5 (WhittakerEilers), 6 (Lowess), 7 (SavitzkyGolay), 8 (Kalman)
        // replace these arms; until then the suite lists them as pending.
        Method::Spline | Method::WhittakerEilers | Method::Lowess | Method::SavitzkyGolay | Method::Kalman => {
            Box::new(every_beat::EveryBeat)
        }
    }
}

/// Checks the input, smooths with `method` and returns strictly increasing times.
pub fn smooth(method: Method, times: &[f64], weights: &[f64], sigma: f64) -> Result<Vec<f64>, SmoothError> {
    if times.len() < MIN_BEATS { return Err(SmoothError::TooFewBeats(times.len())); }
    if weights.len() != times.len() { return Err(SmoothError::LengthMismatch); }
    if times.iter().chain(weights).any(|v| !v.is_finite()) || !sigma.is_finite() { return Err(SmoothError::NotFinite); }
    if !times.windows(2).all(|w| w[0] < w[1]) { return Err(SmoothError::NotIncreasing); }
    let mut out = smoother(method).smooth(times, weights, sigma.max(1e-6))?;
    if out.len() != times.len() || out.iter().any(|v| !v.is_finite()) {
        return Err(SmoothError::Failed(format!("{method:?} returned an unusable curve")));
    }
    make_increasing(&mut out);
    Ok(out)
}
```

The order of the checks matters for `bad_input_is_refused_by_every_method` (length first, then
finiteness, then order — `[0, 1, 2, 3]` with three weights is a length mismatch).

`src/calibrate.rs`:

```rust
/// Root-mean-square difference.
pub fn rms(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len()).max(1) as f64;
    (a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>() / n).sqrt()
}

/// The knob in `[lo, hi]` at which `f(knob)` reaches `target`, for an `f` that grows with the knob;
/// searched geometrically (`lo > 0`) in `steps` halvings.
pub fn bisect(lo: f64, hi: f64, target: f64, steps: usize, mut f: impl FnMut(f64) -> f64) -> f64 {
    let (mut a, mut b) = (lo.ln(), hi.ln());
    for _ in 0..steps {
        let mid = (a + b) / 2.0;
        if f(mid.exp()) < target { a = mid; } else { b = mid; }
    }
    ((a + b) / 2.0).exp()
}

/// The odd window (3 … `max`) whose fit's RMS residual is closest to `sigma`.
pub fn best_odd_window(times: &[f64], sigma: f64, max: usize, fit: impl Fn(usize) -> Vec<f64>) -> usize {
    let mut best = (f64::INFINITY, 3);
    let mut w = 3;
    while w <= max.max(3) {
        let err = (rms(&fit(w), times) - sigma).abs();
        if err < best.0 { best = (err, w); }
        w += 2;
    }
    best.1
}

/// Each value at least 1 µs after the one before.
pub fn make_increasing(v: &mut [f64]) {
    for i in 1..v.len() {
        if v[i] <= v[i - 1] { v[i] = v[i - 1] + 1e-6; }
    }
}
```

`src/every_beat.rs`: returns `times.to_vec()`.

`src/moving_line.rs`: for each beat, a least-squares line over the beats `i − h … i + h` (clipped at
the ends, so the window shrinks to one side there), evaluated at `i`; the window `2h + 1` is
`best_odd_window(times, sigma, 65, |w| fit(times, w))`. O(n · w) with running sums is fine.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-beat-smoothing --release && cargo xtask arch-check`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add Cargo.toml Cargo.lock crates/beat-smoothing xtask
git commit -m "feat(beat-smoothing): a crate for smoothing beat times — trait, calibration, moving line and the shared suite"
```
