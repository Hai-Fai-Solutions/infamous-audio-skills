//! The engine's read-only telemetry handle.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use infamous_application::{EngineHealth, EngineTelemetry, Peak, TelemetrySnapshot};
use infamous_units::{FrameCount, SampleRate};

use crate::live::Shared;

/// Where the current run's shared values live; replaced when the engine restarts its stream.
///
/// The mutex is only ever taken on the main thread — the engine publishes into the shared
/// values without it — and it is never held while anything else runs, so it is uncontended.
pub(crate) type SharedCell = Arc<Mutex<Option<Arc<Shared>>>>;

/// Cheap to clone; reads only atomics of the current run.
#[derive(Debug, Clone)]
pub struct EngineTelemetryHandle {
    cell: SharedCell,
    idle_buffer_frames: u32,
}

impl EngineTelemetryHandle {
    pub(crate) fn new(cell: SharedCell, idle_buffer_frames: u32) -> Self {
        Self {
            cell,
            idle_buffer_frames,
        }
    }

    /// The values of the current run, or the idle ones when nothing runs.
    fn current(&self) -> Option<Arc<Shared>> {
        self.cell
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl EngineTelemetry for EngineTelemetryHandle {
    fn snapshot(&self) -> TelemetrySnapshot {
        let Some(shared) = self.current() else {
            return TelemetrySnapshot {
                health: EngineHealth {
                    dsp_load: 0.0,
                    xruns: 0,
                    underruns: 0,
                    read_errors: 0,
                    plugin_failures: 0,
                    sample_rate: SampleRate(0),
                    buffer_frames: self.idle_buffer_frames,
                    resampling: false,
                    playing: false,
                    position: FrameCount(0),
                },
                master: Peak::default(),
                stems: Vec::new(),
            };
        };
        let buffer = shared.buffer_frames.load(Ordering::Relaxed);
        let transport = shared.position.load(Ordering::Relaxed);
        let latency = shared.latency.load(Ordering::Relaxed);
        // What is being heard: the transport minus the total latency (spec §5).
        let heard = transport.saturating_sub(latency + u64::from(buffer));
        TelemetrySnapshot {
            health: EngineHealth {
                dsp_load: f32::from_bits(shared.dsp_load_bits.load(Ordering::Relaxed)),
                xruns: shared.xruns.load(Ordering::Relaxed),
                underruns: shared.underruns.load(Ordering::Relaxed),
                read_errors: shared.read_errors.load(Ordering::Relaxed),
                plugin_failures: shared.plugin_failures.load(Ordering::Relaxed),
                sample_rate: SampleRate(shared.sample_rate.load(Ordering::Relaxed)),
                buffer_frames: buffer,
                resampling: shared.resampling.load(Ordering::Relaxed),
                playing: shared.playing.load(Ordering::Relaxed),
                position: FrameCount(heard),
            },
            master: shared.meters.take_master(),
            stems: shared.meters.take_stems(),
        }
    }
}
