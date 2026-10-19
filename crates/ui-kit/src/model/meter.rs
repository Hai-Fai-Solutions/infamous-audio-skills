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

/// Why [`MeterBallistics::new`] rejected a range.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MeterError {
    /// One of the bounds was NaN or infinite.
    #[error("meter range must be finite")]
    NotFinite,
    /// The floor was not strictly below the ceiling (an empty or inverted range).
    #[error("floor must be below ceiling")]
    EmptyRange,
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
    ///
    /// A non-finite bound ([`MeterError::NotFinite`]) or an empty/inverted range
    /// ([`MeterError::EmptyRange`]) is rejected: equal bounds would divide by zero in
    /// [`Self::fill`], and NaN/inverted bounds would make `f32::clamp` panic in
    /// [`Self::advance`].
    pub fn new(kind: MeterKind, floor_db: f32, ceiling_db: f32) -> Result<Self, MeterError> {
        if !floor_db.is_finite() || !ceiling_db.is_finite() {
            return Err(MeterError::NotFinite);
        }
        if floor_db >= ceiling_db {
            return Err(MeterError::EmptyRange);
        }
        Ok(Self::raw(kind, floor_db, ceiling_db))
    }

    /// The default level meter, -60..0 dBFS.
    pub fn level() -> Self {
        Self::raw(MeterKind::Level, -60.0, 0.0)
    }

    /// The default gain-reduction meter, 0..24 dB.
    pub fn gain_reduction() -> Self {
        Self::raw(MeterKind::GainReduction, 0.0, 24.0)
    }

    /// Builds the ballistics over an already-known-valid range (the two defaults above,
    /// or a [`Self::new`] result), skipping the validation every caller would pass.
    fn raw(kind: MeterKind, floor_db: f32, ceiling_db: f32) -> Self {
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

    /// Feeds one reading taken `dt` seconds after the previous one. A non-positive `dt`
    /// (a paused or rewound clock) advances nothing rather than extending the peak hold.
    /// A non-finite reading (NaN or ±inf from a broken source) is no reading at all: the
    /// level, the hold and the clip latch keep their state.
    pub fn advance(&mut self, reading_db: f32, dt: f32) {
        if !reading_db.is_finite() {
            return;
        }
        let dt = dt.max(0.0);
        // Headroom keeps extreme readings finite for later arithmetic while still letting an
        // out-of-range peak drive the attack, the hold and the clip latch. `new` guarantees
        // finite, ordered bounds, so this clamp can never panic.
        let reading = reading_db.clamp(self.floor_db - 1.0e3, self.ceiling_db + 1.0e3);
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
        // `new` rejects equal bounds, so the denominator is never zero; `db` and both
        // bounds are finite (see `advance`), so the clamp never sees NaN either.
        ((db - self.floor_db) / (self.ceiling_db - self.floor_db)).clamp(0.0, 1.0)
    }
}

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

    #[test]
    fn a_nan_range_is_an_error() {
        assert_eq!(
            MeterBallistics::new(MeterKind::Level, f32::NAN, 0.0).err(),
            Some(MeterError::NotFinite),
            "a NaN bound cannot define a span"
        );
        assert_eq!(
            MeterBallistics::new(MeterKind::GainReduction, 0.0, f32::INFINITY).err(),
            Some(MeterError::NotFinite),
            "an infinite bound cannot either"
        );
    }

    #[test]
    fn an_inverted_or_empty_range_is_an_error() {
        assert_eq!(
            MeterBallistics::new(MeterKind::Level, 0.0, -3000.0).err(),
            Some(MeterError::EmptyRange),
            "an inverted range has no meaningful fill"
        );
        assert_eq!(
            MeterBallistics::new(MeterKind::Level, -10.0, -10.0).err(),
            Some(MeterError::EmptyRange),
            "equal bounds would divide by zero in `fraction`"
        );
    }

    #[test]
    fn advance_never_panics_on_nan_readings() {
        let mut meter = MeterBallistics::level();
        meter.advance(-24.0, 0.033);
        let (level, hold) = (meter.level_db(), meter.hold_db());
        for reading in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            meter.advance(reading, 0.033);
            assert_eq!(
                meter.level_db(),
                level,
                "a non-finite reading holds the last level"
            );
            assert_eq!(meter.hold_db(), hold, "and the held peak");
            assert!(!meter.is_clipped(), "and never latches a clip");
        }
        assert!(
            (meter.fill() - 0.6).abs() < 1e-6,
            "the held level still maps to its fill"
        );
    }

    #[test]
    fn fill_stays_in_zero_to_one() {
        let mut meter = MeterBallistics::level();
        for reading in [-1.0e9, -60.0, -30.0, 0.0, 1.0e9, f32::NAN] {
            meter.advance(reading, 0.033);
            let (fill, hold) = (meter.fill(), meter.hold_fill());
            assert!(
                (0.0..=1.0).contains(&fill),
                "fill {fill} is out of range for reading {reading}"
            );
            assert!(
                (0.0..=1.0).contains(&hold),
                "hold fill {hold} is out of range for reading {reading}"
            );
        }
        let mut custom = MeterBallistics::new(MeterKind::Level, -30.0, 6.0)
            .expect("a finite, non-empty range is valid");
        custom.advance(1.0e9, 0.033);
        assert_eq!(custom.fill(), 1.0, "a reading above the ceiling fills");
        custom.advance(-1.0e9, 100.0);
        assert_eq!(custom.fill(), 0.0, "a reading below the floor empties");
    }

    #[test]
    fn a_custom_range_maps_the_reading_to_the_fill() {
        let mut meter = MeterBallistics::new(MeterKind::Level, -30.0, 6.0)
            .expect("a finite, non-empty range is valid");
        meter.advance(-12.0, 0.033);
        assert!(
            (meter.fill() - 0.5).abs() < 1e-6,
            "-12 dB is halfway through -30..6"
        );
        meter.advance(6.0, 0.033);
        assert_eq!(meter.fill(), 1.0, "the ceiling fills the bar");
        meter.advance(-30.0, 100.0);
        assert_eq!(meter.fill(), 0.0, "the floor empties it");
    }
}
