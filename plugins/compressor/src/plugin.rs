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
        let settings = self.params.settings();
        self.compressor = Some(Compressor::new(
            SampleRate(config.sample_rate as u32),
            settings,
        ));
        self.applied = settings.clamped();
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
        let Some(compressor) = self.compressor.as_mut() else {
            return ProcessStatus::Error("process called before activate");
        };
        let settings = self.params.settings().clamped();
        if settings != self.applied {
            compressor.set_settings(settings);
            self.applied = settings;
        }
        compressor.process(buffer.as_slice());
        ProcessStatus::Normal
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
}
