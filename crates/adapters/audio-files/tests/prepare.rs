//! The real adapters behind the use case: WAV at 44.1 kHz becomes a 48 kHz cache entry.

use infamous_adapter_audio_files::{FileSourceCache, RubatoFactory, SymphoniaDecoder};
use infamous_application::{CancelToken, PrepareSource, SourceOpener};
use infamous_units::{FrameCount, SampleRate};

#[test]
fn a_wav_file_is_prepared_and_readable_at_the_project_rate() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("tone.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    for n in 0..44_100 {
        let v = (2.0 * std::f32::consts::PI * 440.0 * n as f32 / 44_100.0).sin() * 0.5;
        w.write_sample((v * 32_767.0) as i16).unwrap();
    }
    w.finalize().unwrap();

    let cache = FileSourceCache::new(dir.path().join("cache"));
    let factory = RubatoFactory;
    let prepared = PrepareSource::new(&SymphoniaDecoder, &factory, &cache)
        .run(&wav, SampleRate(48_000), &CancelToken::new(), &mut |_| {})
        .unwrap();
    assert!(!prepared.from_cache);
    assert_eq!(prepared.info.frames, FrameCount(48_000));

    let mut reader = cache.open(&prepared.key).unwrap();
    let mut out = vec![0.0_f32; 48_000];
    assert_eq!(reader.read(FrameCount(0), &mut out).unwrap(), 48_000);
    let peak = out[2_000..46_000]
        .iter()
        .fold(0.0_f32, |m, v| m.max(v.abs()));
    assert!((peak - 0.5).abs() < 0.02, "peak {peak}");

    let again = PrepareSource::new(&SymphoniaDecoder, &factory, &cache)
        .run(&wav, SampleRate(48_000), &CancelToken::new(), &mut |_| {})
        .unwrap();
    assert!(again.from_cache);
}
