//! Read-only engine telemetry for the user interface (spec S13).

use infamous_domain::{SlotId, StemId};
use infamous_units::Db;

use crate::engine_ports::EngineHealth;

/// Peak amplitude of a stereo signal since the last read, linear.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Peak {
    /// Left channel.
    pub left: f32,
    /// Right channel.
    pub right: f32,
}

impl Peak {
    /// The larger of each channel.
    pub fn max(self, other: Peak) -> Peak {
        Peak {
            left: self.left.max(other.left),
            right: self.right.max(other.right),
        }
    }

    /// The louder channel in decibels; silence and non-finite values give [`Db::FLOOR`].
    pub fn to_db(self) -> Db {
        let loudest = [self.left, self.right]
            .into_iter()
            .filter(|v| v.is_finite())
            .fold(0.0_f32, f32::max);
        if loudest <= 0.0 {
            Db::FLOOR
        } else {
            Db::from_linear(loudest)
        }
    }
}

/// Everything the UI reads each tick.
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetrySnapshot {
    /// Health, including the heard playhead position.
    pub health: EngineHealth,
    /// Master peak since the previous snapshot.
    pub master: Peak,
    /// Peak per stem since the previous snapshot.
    pub stems: Vec<(StemId, Peak)>,
}

/// Wait-free access to the engine's published values.
pub trait EngineTelemetry: Send + Sync {
    /// Reads (and resets the peaks of) the current values. Never blocks.
    fn snapshot(&self) -> TelemetrySnapshot;
}

/// Something that happened inside the engine since the last poll.
///
/// One variant per event the engine reports, with the same meaning: the composition root
/// turns them into what the user sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineNotice {
    /// The device failed or disappeared.
    DeviceLost,
    /// Playback continues on a (possibly different) device.
    DeviceRecovered {
        /// Rate of the new device stream.
        sample_rate: u32,
        /// Whether the output resampler is in use.
        resampling: bool,
    },
    /// No device could be opened again.
    RecoveryFailed(String),
    /// Reader underruns since the last poll.
    UnderrunsIncreased(u64),
    /// Source reads that failed since the last poll; the affected stems are silent.
    SourceReadErrors(u64),
    /// Callbacks over budget since the last poll.
    XrunsIncreased(u64),
    /// A plugin changed its own state, for example from its own editor.
    PluginStateChanged {
        /// The slot whose plugin changed.
        slot: SlotId,
    },
    /// A plugin asked to be restarted; the engine rebuilt the effect and carried its state
    /// over.
    PluginRestarted {
        /// The slot that was rebuilt.
        slot: SlotId,
    },
    /// A plugin asked to be restarted but the rebuilt effect chain could not be compiled.
    PluginRestartFailed {
        /// The slot that asked to be restarted.
        slot: SlotId,
        /// Why the chain could not be built.
        reason: String,
    },
    /// `process` failed `count` more times for this slot since the last poll.
    PluginProcessFailures {
        /// The slot whose plugin failed.
        slot: SlotId,
        /// Failures since the last poll.
        count: u64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_units::Db;

    #[test]
    fn silence_is_the_default_and_sits_at_the_floor() {
        assert_eq!(Peak::default().to_db(), Db::FLOOR);
    }

    #[test]
    fn the_db_value_follows_the_louder_channel() {
        let peak = Peak {
            left: 0.5,
            right: 1.0,
        };
        assert!((peak.to_db().0 - 0.0).abs() < 1e-4);
        let half = Peak {
            left: 0.5,
            right: 0.1,
        };
        assert!((half.to_db().0 - (-6.0206)).abs() < 1e-3);
    }

    #[test]
    fn max_takes_each_channel_separately() {
        let m = Peak {
            left: 0.2,
            right: 0.9,
        }
        .max(Peak {
            left: 0.4,
            right: 0.1,
        });
        assert_eq!(
            m,
            Peak {
                left: 0.4,
                right: 0.9
            }
        );
    }

    #[test]
    fn non_finite_values_read_as_silence() {
        assert_eq!(
            Peak {
                left: f32::NAN,
                right: f32::INFINITY
            }
            .to_db(),
            Db::FLOOR
        );
    }
}
