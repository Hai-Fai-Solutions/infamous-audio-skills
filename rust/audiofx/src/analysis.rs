use crate::types::{AudioBuffer, CompressorParams, CompressorModel, SuggestedPreset, Preset};

#[derive(Debug)]
pub struct AnalysisResult {
    pub rms_db: f32,
    pub peak_db: f32,
    pub dynamic_range_db: f32,
    pub transient_density: f32,
    pub spectral_centroid: f32,
}

/// Compute RMS in dB from samples.
fn rms_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return f32::NEG_INFINITY;
    }
    let mean_sq: f32 = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    10.0 * mean_sq.sqrt().log10()
}

/// Compute peak level in dB.
fn peak_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return f32::NEG_INFINITY;
    }
    let peak = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    if peak == 0.0 {
        return f32::NEG_INFINITY;
    }
    20.0 * peak.log10()
}

/// Count transient onsets (first derivative exceeds threshold), normalized to 0..1.
fn transient_density(samples: &[f32]) -> f32 {
    if samples.len() < 2 {
        return 0.0;
    }
    let threshold = 0.05;
    let mut count = 0;
    for i in 1..samples.len() {
        if (samples[i] - samples[i - 1]).abs() > threshold {
            count += 1;
        }
    }
    (count as f32 / samples.len() as f32).min(1.0)
}

/// Simple spectral centroid via first 1024 FFT-like bins (weighted average of index).
fn spectral_centroid(samples: &[f32], sample_rate: u32) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    // Use DFT on first 1024 samples (or fewer) for centroid approximation
    let n = samples.len().min(1024);
    let fft_size = next_power_of_two(n);
    let bin_hz = sample_rate as f32 / fft_size as f32;
    let half_bins = fft_size / 2;

    let mut weighted_sum = 0.0_f32;
    let mut magnitude_sum = 0.0_f32;

    for k in 0..half_bins {
        let mut real = 0.0_f32;
        let mut imag = 0.0_f32;
        for t in 0..n {
            let angle = 2.0 * std::f32::consts::PI * k as f32 * t as f32 / fft_size as f32;
            real += samples[t] * angle.cos();
            imag -= samples[t] * angle.sin();
        }
        let mag = (real * real + imag * imag).sqrt();
        weighted_sum += k as f32 * bin_hz * mag;
        magnitude_sum += mag;
    }

    if magnitude_sum == 0.0 {
        return 0.0;
    }
    weighted_sum / magnitude_sum
}

fn next_power_of_two(n: usize) -> usize {
    let mut p = 1;
    while p < n {
        p *= 2;
    }
    p
}

/// Analyze audio buffer and suggest the best preset.
pub fn analyze_and_suggest(buffer: &AudioBuffer) -> SuggestedPreset {
    let rms = rms_db(&buffer.samples);
    let peak = peak_db(&buffer.samples);
    let dyn_range = peak - rms;
    let trans = transient_density(&buffer.samples);
    let centroid = spectral_centroid(&buffer.samples, buffer.sample_rate);

    // Decision logic:
    // - High transient density + high centroid → Drums
    // - Low centroid + moderate dynamics → Bass
    // - Moderate everything → Vocals
    // - Mid-range centroid + moderate transients → Guitar
    // - Low dynamics + low transients → Master

    let suggested = if trans > 0.15 && centroid > 3000.0 {
        Preset::Drums
    } else if centroid < 500.0 && dyn_range > 15.0 {
        Preset::Bass
    } else if centroid > 1500.0 && centroid <= 3000.0 {
        Preset::Vocals
    } else if centroid > 800.0 && centroid <= 2000.0 {
        Preset::Guitar
    } else {
        Preset::Master
    };

    SuggestedPreset {
        name: format!("{:?}", suggested).to_lowercase(),
        params: suggested.params(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_db_of_silent_signal_is_neg_infinity() {
        assert!(rms_db(&[]).is_infinite());
        assert!(rms_db(&vec![0.0; 100]).is_infinite());
    }

    #[test]
    fn rms_db_of_full_scale_sine_is_near_0() {
        let samples: Vec<f32> = (0..441).map(|i| (2.0 * std::f32::consts::PI * i as f32 / 441.0).sin()).collect();
        let db = rms_db(&samples);
        assert!(db > -2.0 && db < -1.0); // ~-1.5 dB (10*log10 of RMS amplitude)
    }

    #[test]
    fn transient_density_of_impulse_train_is_high() {
        let mut samples = vec![0.0; 1000];
        for i in (0..1000).step_by(10) {
            samples[i] = 1.0;
        }
        let td = transient_density(&samples);
        assert!(td > 0.05);
    }

    #[test]
    fn transient_density_of_constant_signal_is_zero() {
        assert_eq!(transient_density(&vec![0.5; 100]), 0.0);
    }

    #[test]
    fn analyze_returns_suggested_preset() {
        let buffer = AudioBuffer {
            samples: vec![0.0; 100],
            sample_rate: 44100,
        };
        let result = analyze_and_suggest(&buffer);
        assert!(!result.name.is_empty());
        assert!((0.0..=100.0).contains(&result.params.wet_pct));
    }
}
