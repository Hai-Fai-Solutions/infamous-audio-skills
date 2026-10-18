//! A CLAP plugin for tests of the host (`com.hai-fai.infamous.test-fixture`).
//!
//! It lets the host tests cover latency compensation, restarts and error handling with a real
//! plugin, through four parameters. Their contracts differ over the plugin's lifetime, which is
//! what makes the fixture useful:
//!
//! - `gain` is applied on every `process()` call, so a change is audible on the very next block.
//! - `latency` only changes what is *reported*. While the parameter differs from the last value
//!   announced to the host, `process()` announces it again — that announcement is how the host
//!   learns it must restart the plugin and recompute its PDC. The *applied* delay is latched
//!   in `activate()` and never changes while running, so a new `latency` only moves the signal
//!   once the host has (re)activated the plugin; until then the old delay keeps playing.
//! - `fail`, while set, makes `process()` return an error before any DSP: no sample is written
//!   to the delay line, no latency is announced, and the buffer is left as it arrived.
//! - `emit` makes `process()` send that many note events to the host's output event buffer, so
//!   the host tests can prove that a plugin flooding the output side never makes the audio thread
//!   allocate. It defaults to 0, so every other test sees a quiet plugin.
//!
//! It is never part of release packaging — `cargo xtask package-plugins` leaves it out by
//! default, so a shippable output folder never contains a test (final review Fix 3) — but CI
//! packages it with `--include-test-fixtures` (the `plugin-validate` mise task) to validate
//! this fixture through the same path as the plugins that ship.

use std::num::NonZeroU32;
use std::sync::Arc;

use infamous_plugin_sdk::{EMAIL, URL, VENDOR, clap_id, db_param};
use infamous_units::Db;
use nice_plug::midi::{Channel, Key, VoiceID};
use nice_plug::prelude::*;

/// Largest delay (and reported latency) in frames.
pub const MAX_LATENCY: usize = 4_096;

/// Parameters of the fixture.
#[derive(Params)]
pub struct FixtureParams {
    /// Gain in dB.
    #[id = "gain"]
    pub gain: FloatParam,
    /// Delay in frames, reported as latency.
    #[id = "latency"]
    pub latency: IntParam,
    /// While set, `process` reports an error.
    #[id = "fail"]
    pub fail: BoolParam,
    /// Note events `process` emits to the host per block, 0..=8192.
    #[id = "emit"]
    pub emit: IntParam,
}

impl Default for FixtureParams {
    fn default() -> Self {
        Self {
            gain: db_param("Gain", Db(0.0), (Db(-60.0), Db(24.0))),
            latency: IntParam::new(
                "Latency",
                0,
                IntRange::Linear {
                    min: 0,
                    max: MAX_LATENCY as i32,
                },
            ),
            fail: BoolParam::new("Fail", false),
            emit: IntParam::new(
                "Emit",
                0,
                IntRange::Linear {
                    min: 0,
                    // Far more than the host reserves per block (256), so tests can cross it.
                    max: 8_192,
                },
            ),
        }
    }
}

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

/// The fixture plugin.
pub struct Fixture {
    params: Arc<FixtureParams>,
    /// Per channel a ring of `MAX_LATENCY + 1` samples, allocated in `activate`.
    rings: Vec<Vec<f32>>,
    write: usize,
    /// Delay in force; changes only when the host (re)activates the plugin.
    active_delay: usize,
    /// Latency last announced to the host.
    reported: i32,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            params: Arc::new(FixtureParams::default()),
            rings: Vec::new(),
            write: 0,
            active_delay: 0,
            reported: 0,
        }
    }
}

impl Plugin for Fixture {
    const NAME: &'static str = "Infamous Test Fixture";
    const VENDOR: &'static str = VENDOR;
    const URL: &'static str = URL;
    const EMAIL: &'static str = EMAIL;
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = LAYOUTS;
    /// Note *output* only — `emit` writes note events to the host's output event buffer.
    const MIDI_OUTPUT: MidiConfig = MidiConfig::Basic;

    type Editor = ();
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn activate(
        &mut self,
        layout: &AudioIOLayout,
        _config: &BufferConfig,
        context: &mut impl ActivateContext<Self>,
    ) -> bool {
        let channels = layout.main_output_channels.map_or(2, NonZeroU32::get) as usize;
        self.rings = vec![vec![0.0; MAX_LATENCY + 1]; channels];
        self.write = 0;
        self.reported = self.params.latency.value();
        self.active_delay = (self.reported as usize).min(MAX_LATENCY);
        context.set_latency_samples(self.reported as u32);
        true
    }

    fn reset(&mut self) {
        for ring in &mut self.rings {
            ring.fill(0.0);
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        if self.params.fail.value() {
            return ProcessStatus::Error("fixture failure requested");
        }
        // Emit before the DSP so a failing plugin never emits; the host must cope with any
        // count in one block (MAX_FRAMES samples allow far more than EVENT_CAPACITY events).
        for _ in 0..self.params.emit.value() {
            let event = NoteEvent::NoteOn {
                timing: 0,
                voice_id: VoiceID::Wildcard,
                channel: Channel::Number(0),
                key: Key::Number(60),
                velocity: 1.0,
            };
            let _ = context.try_send_event(event);
        }
        let wanted = self.params.latency.value();
        if wanted != self.reported {
            // Asking the host to restart the plugin is what makes the new delay take effect.
            self.reported = wanted;
            context.set_latency_samples(wanted as u32);
        }
        let delay = self.active_delay;
        let gain = Db(self.params.gain.value()).to_linear();
        let size = MAX_LATENCY + 1;
        for (channel, ring) in buffer.as_slice().iter_mut().zip(self.rings.iter_mut()) {
            let mut write = self.write;
            for sample in channel.iter_mut() {
                ring[write] = *sample;
                let read = (write + size - delay) % size;
                *sample = ring[read] * gain;
                write = (write + 1) % size;
            }
        }
        self.write = (self.write + buffer.samples()) % size;
        ProcessStatus::Normal
    }
}

impl ClapPlugin for Fixture {
    const CLAP_ID: &'static str = clap_id!("test-fixture");
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Test fixture, not for users");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::Utility];
}

nice_plug::nice_export_clap!(Fixture);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_not_a_product_id() {
        assert_eq!(Fixture::CLAP_ID, "com.hai-fai.infamous.test-fixture");
    }

    #[test]
    fn the_default_latency_is_zero() {
        assert_eq!(FixtureParams::default().latency.value(), 0);
    }
}
