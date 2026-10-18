# Task 13 — Meter ballistics

> This is Task 13 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 13: Meter ballistics

**Files:**
- Create: `crates/ui-kit/src/model/{mod.rs,meter.rs}`
- Modify: `crates/ui-kit/src/lib.rs`

**Interfaces:**
- Consumes: nothing.
- Produces (`infamous_ui_kit::model`):

```rust
pub struct MeterReading { pub peak_db: f32 }                 // Debug, Clone, Copy, PartialEq
pub trait MeterSource { fn read(&self) -> MeterReading; }    // wait-free; the engine/plugin implements it
pub enum MeterKind { Level, GainReduction }                  // Copy, Eq
pub const FALL_DB_PER_SECOND: f32 = 20.0;   pub const HOLD_SECONDS: f32 = 1.5;
pub struct MeterBallistics { /* kind, floor, ceiling, level, hold, hold_remaining, clipped */ }   // Debug, Clone
impl MeterBallistics {
    pub fn new(kind: MeterKind, floor_db: f32, ceiling_db: f32) -> Self;
    pub fn level() -> Self;            // Level, -60..0 dBFS
    pub fn gain_reduction() -> Self;   // GainReduction, 0..24 dB (positive reduction)
    pub fn advance(&mut self, reading_db: f32, dt: f32);      // NaN counts as the floor
    pub fn level_db(&self) -> f32;  pub fn hold_db(&self) -> f32;
    pub fn fill(&self) -> f32;      pub fn hold_fill(&self) -> f32;   // 0..=1 from floor to ceiling
    pub fn is_clipped(&self) -> bool;  pub fn reset_clip(&mut self);
    pub fn kind(&self) -> MeterKind;   pub fn text(&self) -> String;  // "-3.0 dB" of the held peak
}
```

Behaviour (spec section 5): instant attack, release at 20 dB/s, never below the floor; the peak is
held for 1.5 s and then falls (never below the bar); a `Level` meter latches a clip at a reading of
0 dBFS or more until `reset_clip`; a `GainReduction` meter never clips. The audio thread is never
involved: a `MeterSource` returns a snapshot of atomics the engine or plugin publishes.

- [ ] **Step 1: Write the failing tests**

Add `pub mod model;` to `lib.rs` (between `input` and `value`).

`crates/ui-kit/src/model/mod.rs` (this version has only the meter; Task 14 adds the others):

```rust
//! View-models of the widgets that are not dials or sliders.

mod meter;

pub use meter::{
    FALL_DB_PER_SECOND, HOLD_SECONDS, MeterBallistics, MeterKind, MeterReading, MeterSource,
};
```

`crates/ui-kit/src/model/meter.rs` (tests only for now):

```rust
//! Meter readings and ballistics, without any drawing.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attack_is_instant_and_release_follows_the_fall_rate() {
        let mut meter = MeterBallistics::level();
        meter.advance(-6.0, 0.033);
        assert_eq!(meter.level_db(), -6.0);
        meter.advance(-60.0, 0.5);
        assert!(
            (meter.level_db() - -16.0).abs() < 1e-4,
            "10 dB lower after half a second"
        );
    }

    #[test]
    fn the_level_never_falls_below_the_floor() {
        let mut meter = MeterBallistics::level();
        meter.advance(-10.0, 0.0);
        meter.advance(-200.0, 100.0);
        assert_eq!(meter.level_db(), -60.0);
        assert_eq!(meter.fill(), 0.0);
    }

    #[test]
    fn the_peak_is_held_then_falls() {
        let mut meter = MeterBallistics::level();
        meter.advance(-3.0, 0.0);
        meter.advance(-40.0, 1.0);
        assert_eq!(meter.hold_db(), -3.0, "still held after 1 s");
        meter.advance(-40.0, 1.0);
        assert!(meter.hold_db() < -3.0, "released after 2 s");
        assert!(meter.hold_db() >= meter.level_db());
    }

    #[test]
    fn clip_latches_until_reset() {
        let mut meter = MeterBallistics::level();
        meter.advance(0.0, 0.01);
        meter.advance(-30.0, 0.01);
        assert!(meter.is_clipped());
        meter.reset_clip();
        assert!(!meter.is_clipped());
    }

    #[test]
    fn a_gain_reduction_meter_fills_with_positive_reduction_and_never_clips() {
        let mut meter = MeterBallistics::gain_reduction();
        meter.advance(12.0, 0.033);
        assert!((meter.fill() - 0.5).abs() < 1e-6);
        meter.advance(30.0, 0.033);
        assert_eq!(meter.fill(), 1.0);
        assert!(!meter.is_clipped());
    }

    #[test]
    fn nan_readings_count_as_silence() {
        let mut meter = MeterBallistics::level();
        meter.advance(f32::NAN, 0.033);
        assert_eq!(meter.level_db(), -60.0);
    }

    #[test]
    fn a_non_positive_dt_advances_nothing() {
        let mut meter = MeterBallistics::level();
        meter.advance(-3.0, 0.0);
        // A negative or NaN dt must neither fall the level nor extend the hold.
        meter.advance(-40.0, -1.0);
        assert_eq!(
            meter.hold_db(),
            -3.0,
            "a negative dt does not extend the hold"
        );
        meter.advance(-40.0, f32::NAN);
        assert_eq!(meter.hold_db(), -3.0, "a NaN dt does not freeze the hold");
        assert_eq!(meter.level_db(), -3.0, "no release happened");
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features model::`
Expected: FAIL to compile: ``cannot find type `MeterBallistics` in this scope``.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `meter.rs` with:

```rust
//! Meter readings and ballistics, without any drawing.

/// One snapshot of a level, published by the engine or a plugin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterReading {
    /// Peak in dB: dBFS for a level meter, positive reduction for a gain-reduction meter.
    pub peak_db: f32,
}

/// A wait-free source of readings (atomics owned by the engine or plugin). Called on the GUI thread.
pub trait MeterSource {
    /// The most recent reading.
    fn read(&self) -> MeterReading;
}

/// What a meter shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeterKind {
    /// Level in dBFS from the floor up to 0.
    Level,
    /// Gain reduction in positive dB from 0 down.
    GainReduction,
}

/// Fall rate of the bar and the held peak after the hold time, in dB per second.
pub const FALL_DB_PER_SECOND: f32 = 20.0;
/// How long a peak is held before it falls, in seconds.
pub const HOLD_SECONDS: f32 = 1.5;

/// Smooths readings into what is drawn: instant attack, slow release, peak hold, clip latch.
#[derive(Debug, Clone)]
pub struct MeterBallistics {
    kind: MeterKind,
    floor_db: f32,
    ceiling_db: f32,
    level_db: f32,
    hold_db: f32,
    hold_remaining: f32,
    clipped: bool,
}

impl MeterBallistics {
    /// A meter over `floor_db..ceiling_db`; larger readings are "more" for both kinds.
    pub fn new(kind: MeterKind, floor_db: f32, ceiling_db: f32) -> Self {
        Self {
            kind,
            floor_db,
            ceiling_db,
            level_db: floor_db,
            hold_db: floor_db,
            hold_remaining: 0.0,
            clipped: false,
        }
    }

    /// The default level meter, -60..0 dBFS.
    pub fn level() -> Self {
        Self::new(MeterKind::Level, -60.0, 0.0)
    }

    /// The default gain-reduction meter, 0..24 dB.
    pub fn gain_reduction() -> Self {
        Self::new(MeterKind::GainReduction, 0.0, 24.0)
    }

    /// Feeds one reading taken `dt` seconds after the previous one. A non-positive `dt`
    /// (a paused or rewound clock) advances nothing rather than extending the peak hold.
    pub fn advance(&mut self, reading_db: f32, dt: f32) {
        let dt = dt.max(0.0);
        let reading = if reading_db.is_nan() {
            self.floor_db
        } else {
            // Headroom keeps extreme readings finite for later arithmetic while still letting an
            // out-of-range peak drive the attack, the hold and the clip latch.
            reading_db.clamp(self.floor_db - 1.0e3, self.ceiling_db + 1.0e3)
        };
        let fall = FALL_DB_PER_SECOND * dt;
        self.level_db = reading.max(self.level_db - fall).max(self.floor_db);
        if reading >= self.hold_db {
            self.hold_db = reading;
            self.hold_remaining = HOLD_SECONDS;
        } else {
            self.hold_remaining -= dt;
            if self.hold_remaining <= 0.0 {
                self.hold_db = (self.hold_db - fall).max(self.level_db).max(self.floor_db);
            }
        }
        if self.kind == MeterKind::Level && reading >= 0.0 {
            self.clipped = true;
        }
    }

    /// The bar level in dB.
    pub fn level_db(&self) -> f32 {
        self.level_db
    }

    /// The held peak in dB.
    pub fn hold_db(&self) -> f32 {
        self.hold_db
    }

    /// Bar fill, `0..=1`, from the floor to the ceiling.
    pub fn fill(&self) -> f32 {
        self.fraction(self.level_db)
    }

    /// Peak-hold marker position, `0..=1`.
    pub fn hold_fill(&self) -> f32 {
        self.fraction(self.hold_db)
    }

    /// True after a reading reached 0 dBFS, until [`Self::reset_clip`].
    pub fn is_clipped(&self) -> bool {
        self.clipped
    }

    /// Clears the clip latch (the user clicked the meter).
    pub fn reset_clip(&mut self) {
        self.clipped = false;
    }

    /// The kind of meter.
    pub fn kind(&self) -> MeterKind {
        self.kind
    }

    /// Text for accessibility: the held peak.
    pub fn text(&self) -> String {
        format!("{:.1} dB", self.hold_db)
    }

    fn fraction(&self, db: f32) -> f32 {
        ((db - self.floor_db) / (self.ceiling_db - self.floor_db)).clamp(0.0, 1.0)
    }
}
```

- [ ] **Step 4: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features`
Expected: PASS, 76 tests (69 + 7 meter).

- [ ] **Step 5: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add meter ballistics with peak hold and a clip latch"
```

**Expected output:** `rs-check` green; one commit.
