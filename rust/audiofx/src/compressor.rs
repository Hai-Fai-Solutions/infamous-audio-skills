use crate::types::{CompressorParams, CompressorModel};

/// Auto-compute makeup gain from ratio: 20 * log10(ratio/(ratio-1))
pub fn auto_makeup_db(ratio: f32) -> f32 {
    20.0 * (ratio / (ratio - 1.0)).log10()
}

/// Compute exponential smoothing coefficient from time constant in ms and sample rate.
pub fn smoothing_coefficient(time_ms: f32, sample_rate: u32) -> f32 {
    let time_s = time_ms / 1000.0;
    let rc = time_s * sample_rate as f32;
    if rc <= 0.0 {
        return 0.0;
    }
    (-1.0 / rc).exp()
}

/// Apply VCA compression to samples.
///
/// Feed-forward design:
/// 1. Envelope follower (rectify + exponential smoothing with attack/release)
/// 2. Knee curve (6 dB soft knee around threshold)
/// 3. Per-sample gain application
/// 4. Dry/wet blend
pub fn compress(
    samples: &[f32],
    params: &CompressorParams,
    sample_rate: u32,
) -> Vec<f32> {
    assert!(matches!(params.model, CompressorModel::Vca));
    assert!((0.0..=100.0).contains(&params.wet_pct), "wet_pct must be 0..100");
    assert!((-60.0..=0.0).contains(&params.threshold_db), "threshold_db must be -60..0");
    assert!((1.0..=20.0).contains(&params.ratio), "ratio must be 1..20");
    assert!((0.1..=100.0).contains(&params.attack_ms), "attack_ms must be 0.1..100");
    assert!((10.0..=1000.0).contains(&params.release_ms), "release_ms must be 10..1000");
    assert!((0.0..=24.0).contains(&params.makeup_db), "makeup_db must be 0..24");

    let attack_coef = smoothing_coefficient(params.attack_ms, sample_rate);
    let release_coef = smoothing_coefficient(params.release_ms, sample_rate);
    let threshold_lin = 10.0_f32.powf(params.threshold_db / 20.0);
    let knee_width = 3.0; // 6 dB total, 3 dB each side of threshold
    let wet = params.wet_pct / 100.0;
    let dry = 1.0 - wet;

    let mut envelope = 0.0_f32;
    let mut output = Vec::with_capacity(samples.len());

    for &sample in samples {
        let abs = sample.abs();
        // Update envelope with attack/release
        let target = if abs > envelope { attack_coef } else { release_coef };
        envelope = envelope * target + abs * (1.0 - target);

        // Compute gain reduction from knee curve
        let gain_db = if envelope >= threshold_lin + knee_width {
            // Fully compressed: target ratio
            let db_above = 20.0 * (envelope / threshold_lin).log10();
            let reduced = db_above / params.ratio;
            (reduced - db_above) / 20.0
        } else if envelope >= threshold_lin - knee_width {
            // Soft knee: linear interpolation
            let t = (envelope - (threshold_lin - knee_width)) / (2.0 * knee_width);
            let db_full = if envelope >= threshold_lin {
                let db_above = 20.0 * (envelope / threshold_lin).log10();
                (db_above / params.ratio) - db_above
            } else {
                0.0
            };
            t * db_full / 20.0
        } else {
            // No compression
            0.0
        };

        let gain_lin = 10.0_f32.powf(gain_db);
        let compressed = sample * gain_lin;
        let makeup = 10.0_f32.powf(params.makeup_db / 20.0);
        let compressed = compressed * makeup;

        output.push(dry * sample + wet * compressed);
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_makeup_for_ratio_4_is_2_4988_db() {
        assert!((auto_makeup_db(4.0) - 2.4988).abs() < 0.01);
    }

    #[test]
    fn auto_makeup_for_ratio_2_is_6_0206_db() {
        assert!((auto_makeup_db(2.0) - 6.0206).abs() < 0.01);
    }

    #[test]
    fn wet_pct_zero_returns_input_unchanged() {
        let params = CompressorParams {
            model: CompressorModel::Vca,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 6.0,
            wet_pct: 0.0,
        };
        let input = vec![0.5, -0.3, 0.8, 0.1];
        let output = compress(&input, &params, 44100);
        assert_eq!(input, output);
    }

    #[test]
    fn smoothing_coefficient_matches_formula() {
        // attack_ms=10, sr=44100 => rc = 10/1000 * 44100 = 441
        // coef = exp(-1/441) ≈ 0.99773
        let coef = smoothing_coefficient(10.0, 44100);
        assert!((coef - 0.99773).abs() < 0.0001);
    }

    #[test]
    fn compress_applies_gain_reduction_above_threshold() {
        // Feed a signal well above threshold so compression engages
        let params = CompressorParams {
            model: CompressorModel::Vca,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 0.1,
            release_ms: 1000.0,
            makeup_db: 0.0,
            wet_pct: 100.0,
        };
        // 0 dB signal (above -20 dB threshold) with ratio 4:1
        // Expected gain reduction: (0 - (-20)) / 4 - (0 - (-20)) = 5 - 20 = -15 dB
        let input = vec![1.0; 1000];
        let output = compress(&input, &params, 44100);
        // After attack, envelope should be at 1.0, gain reduction ~-15 dB
        assert!(output[500] < output[0]); // compression engaged
    }

    #[test]
    #[should_panic(expected = "wet_pct must be 0..100")]
    fn rejects_wet_pct_out_of_range() {
        let params = CompressorParams {
            model: CompressorModel::Vca,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 6.0,
            wet_pct: 150.0,
        };
        compress(&[0.5], &params, 44100);
    }
}
