//! The `nice-plug` plugin around the DSP compressor.

use std::num::NonZeroU32;
use std::sync::Arc;

use infamous_dsp::{AudioEffect, Compressor, CompressorSettings};
use infamous_plugin_sdk::{EMAIL, URL, VENDOR, clap_id};
use infamous_units::SampleRate;
use nice_plug::prelude::*;

use crate::CompressorParams;

/// Stereo first (the default layout), mono second.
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

/// The compressor plugin.
pub struct InfamousCompressor {
    params: Arc<CompressorParams>,
    /// Created in `activate`, when the sample rate is known.
    compressor: Option<Compressor>,
    applied: CompressorSettings,
}

impl Default for InfamousCompressor {
    fn default() -> Self {
        Self {
            params: Arc::new(CompressorParams::default()),
            compressor: None,
            applied: CompressorSettings::default(),
        }
    }
}

impl InfamousCompressor {
    /// Creates the DSP for `rate` from the current parameter values. `activate` calls it; the tests
    /// call it without a host.
    fn start(&mut self, rate: SampleRate) {
        let settings = self.params.settings();
        self.compressor = Some(Compressor::new(rate, settings));
        self.applied = settings.clamped();
    }

    /// The audio work of one block, on plain slices. `process` is only the unwrapping of
    /// nice-plug's `Buffer` around this, so the allocation test can run it without a host.
    fn run(&mut self, channels: &mut [&mut [f32]]) -> ProcessStatus {
        let Some(compressor) = self.compressor.as_mut() else {
            return ProcessStatus::Error("process called before activate");
        };
        let settings = self.params.settings().clamped();
        if settings != self.applied {
            compressor.set_settings(settings);
            self.applied = settings;
        }
        compressor.process(channels);
        ProcessStatus::Normal
    }
}

impl Plugin for InfamousCompressor {
    const NAME: &'static str = "Infamous Compressor";
    const VENDOR: &'static str = VENDOR;
    const URL: &'static str = URL;
    const EMAIL: &'static str = EMAIL;
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = LAYOUTS;

    type Editor = ();
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn activate(
        &mut self,
        _layout: &AudioIOLayout,
        config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.start(SampleRate(config.sample_rate as u32));
        true
    }

    fn reset(&mut self) {
        if let Some(compressor) = self.compressor.as_mut() {
            compressor.reset();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.run(buffer.as_slice())
    }
}

impl ClapPlugin for InfamousCompressor {
    const CLAP_ID: &'static str = clap_id!("compressor");
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("VCA feed-forward compressor with a soft knee");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Compressor,
        ClapFeature::Mono,
        ClapFeature::Stereo,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;
    use assert_no_alloc::assert_no_alloc;
    use infamous_units::Db;

    /// `assert_no_alloc` aborts when code inside its guard allocates; elsewhere this behaves like
    /// the system allocator. Debug builds only: the guard is a no-op in release. It is *this*
    /// crate's test allocator, the one the plugin's own code runs under, which the host's
    /// tests, loading the plugin as a separate library, cannot reach (review finding I4).
    #[cfg(debug_assertions)]
    #[global_allocator]
    static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

    #[test]
    fn processing_a_block_allocates_nothing() {
        let mut plugin = InfamousCompressor::default();
        plugin.start(SampleRate(48_000));
        let (mut left, mut right) = (vec![0.5_f32; 512], vec![-0.4_f32; 512]);
        // The first block belongs to activation, outside the guard.
        assert!(matches!(
            plugin.run(&mut [&mut left, &mut right]),
            ProcessStatus::Normal
        ));
        assert_no_alloc(|| {
            for round in 0..200_u32 {
                if round % 2 == 0 {
                    // The host changed a parameter: `run` sees different settings and applies
                    // them to the DSP.
                    plugin.applied.threshold = Db(-6.0 - f32::from(round as u16 % 50));
                }
                let _ = plugin.run(&mut [&mut left, &mut right]);
            }
        });
    }

    #[test]
    fn processing_before_activation_is_an_error_not_a_panic() {
        let mut plugin = InfamousCompressor::default();
        let mut block = vec![0.1_f32; 64];
        assert!(matches!(
            plugin.run(&mut [&mut block]),
            ProcessStatus::Error(_)
        ));
        assert!(
            block.iter().all(|v| *v == 0.1),
            "the block must stay untouched"
        );
    }

    #[test]
    fn the_clap_id_follows_the_project_convention() {
        assert_eq!(
            InfamousCompressor::CLAP_ID,
            "com.hai-fai.infamous.compressor"
        );
    }

    #[test]
    fn stereo_is_the_default_layout_and_mono_is_offered() {
        assert_eq!(LAYOUTS[0].main_input_channels, NonZeroU32::new(2));
        assert_eq!(LAYOUTS[1].main_input_channels, NonZeroU32::new(1));
        assert_eq!(LAYOUTS[1].main_output_channels, NonZeroU32::new(1));
    }

    #[test]
    fn the_plugin_reports_the_workspace_version() {
        assert_eq!(InfamousCompressor::VERSION, env!("CARGO_PKG_VERSION"));
    }

    /// One block of garbage from a broken upstream effect must not mute the stem for good: the
    /// compressor's envelope would keep a NaN for ever. After the burst, ordinary audio comes
    /// through again (review finding M17, probe V6).
    #[test]
    fn a_burst_of_non_finite_samples_does_not_poison_the_compressor() {
        let mut plugin = InfamousCompressor::default();
        plugin.start(SampleRate(48_000));
        let mut garbage = vec![f32::NAN; 256];
        garbage[10] = f32::INFINITY;
        garbage[11] = f32::NEG_INFINITY;
        garbage[12] = f32::MAX;
        let mut other = garbage.clone();
        let _ = plugin.run(&mut [&mut garbage, &mut other]);

        // Ordinary audio afterwards: finite in, finite out — within a few blocks.
        let mut last = vec![0.0_f32; 512];
        for _ in 0..16 {
            let mut left = vec![0.3_f32; 512];
            let mut right = vec![-0.3_f32; 512];
            let _ = plugin.run(&mut [&mut left, &mut right]);
            last = left;
        }
        assert!(
            last.iter().all(|v| v.is_finite()),
            "the compressor never recovered from a block of non-finite samples"
        );
    }
}
