//! Parameters of the compressor. The ids (`#[id = ...]`) are saved in projects and presets and
//! must never change.

use infamous_dsp::{
    ATTACK_RANGE, CompressorSettings, MAKEUP_RANGE, RATIO_RANGE, RELEASE_RANGE, THRESHOLD_MAX,
    THRESHOLD_MIN, WET_RANGE,
};
use infamous_plugin_sdk::{db_param, milliseconds_param, percent_param, ratio_param};
use infamous_units::{Db, Milliseconds};
use nice_plug::prelude::{FloatParam, Params};

/// The six compressor parameters.
#[derive(Params)]
pub struct CompressorParams {
    /// Level above which compression starts.
    #[id = "threshold"]
    pub threshold: FloatParam,
    /// Compression ratio.
    #[id = "ratio"]
    pub ratio: FloatParam,
    /// Envelope attack time.
    #[id = "attack"]
    pub attack: FloatParam,
    /// Envelope release time.
    #[id = "release"]
    pub release: FloatParam,
    /// Gain applied to the compressed signal.
    #[id = "makeup"]
    pub makeup: FloatParam,
    /// Share of the compressed signal in the output.
    #[id = "wet"]
    pub wet: FloatParam,
}

impl Default for CompressorParams {
    fn default() -> Self {
        let d = CompressorSettings::default();
        Self {
            threshold: db_param("Threshold", d.threshold, (THRESHOLD_MIN, THRESHOLD_MAX)),
            ratio: ratio_param("Ratio", d.ratio, RATIO_RANGE),
            attack: milliseconds_param("Attack", d.attack, ATTACK_RANGE),
            release: milliseconds_param("Release", d.release, RELEASE_RANGE),
            makeup: db_param("Makeup", d.makeup, MAKEUP_RANGE),
            // A compressor you insert is meant to work: fully wet, unlike the v0.11.0 default.
            wet: percent_param("Wet", 100.0, WET_RANGE),
        }
    }
}

impl CompressorParams {
    /// The current parameter values as DSP settings.
    pub fn settings(&self) -> CompressorSettings {
        CompressorSettings {
            threshold: Db(self.threshold.value()),
            ratio: self.ratio.value(),
            attack: Milliseconds(self.attack.value()),
            release: Milliseconds(self.release.value()),
            makeup: Db(self.makeup.value()),
            wet_pct: self.wet.value(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nice_plug::prelude::Param;

    #[test]
    fn parameter_ids_are_stable() {
        let params = CompressorParams::default();
        let mut ids: Vec<String> = params
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect();
        ids.sort();
        assert_eq!(
            ids,
            ["attack", "makeup", "ratio", "release", "threshold", "wet"]
        );
    }

    #[test]
    fn defaults_map_to_the_dsp_defaults_except_wet() {
        let settings = CompressorParams::default().settings();
        let expected = CompressorSettings {
            wet_pct: 100.0,
            ..CompressorSettings::default()
        };
        assert_eq!(settings, expected);
    }

    #[test]
    fn the_parameter_ranges_are_the_dsp_ranges() {
        let p = CompressorParams::default();
        assert_eq!(p.threshold.preview_plain(0.0), THRESHOLD_MIN.0);
        assert_eq!(p.threshold.preview_plain(1.0), THRESHOLD_MAX.0);
        assert!((p.ratio.preview_plain(1.0) - RATIO_RANGE.1).abs() < 1e-4);
        assert!((p.attack.preview_plain(0.0) - ATTACK_RANGE.0.0).abs() < 1e-4);
        assert!((p.release.preview_plain(1.0) - RELEASE_RANGE.1.0).abs() < 1e-2);
        assert_eq!(p.makeup.preview_plain(1.0), MAKEUP_RANGE.1.0);
        assert_eq!(p.wet.preview_plain(1.0), WET_RANGE.1);
    }
}
