//! Opens the real default output device and plays a tone for a second. Ignored by default (CI
//! machines have no sound card): run with `cargo test -p infamous-adapter-engine -- --ignored`.

use std::sync::Arc;
use std::time::Duration;

use infamous_adapter_engine::{
    CpalBackend, EffectRegistry, EngineConfig, MemorySourceOpener, NativeEngine,
};
use infamous_application::{AudioEngine, SourceOpener};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_units::{FrameCount, SampleRate};

#[test]
#[ignore = "needs a sound card"]
fn plays_a_tone_on_the_default_device() {
    let rate = SampleRate(48_000);
    let tone: Vec<f32> = (0..96_000)
        .map(|n| 0.1 * (2.0 * std::f32::consts::PI * 440.0 * n as f32 / 48_000.0).sin())
        .collect();
    let mut opener = MemorySourceOpener::new();
    opener.insert(CacheKey("tone".into()), Channels::Mono, rate, tone);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener);
    let mut spec = GraphSpec::new(rate);
    spec.stems.push(StemSpec {
        id: StemId(1),
        name: "tone".into(),
        source: CacheKey("tone".into()),
        channels: Channels::Mono,
        frames: FrameCount(96_000),
        output: BusId::Master,
        mix: StemMix::default(),
        input_slots: vec![],
        insert_slots: vec![],
        time_map: TimeMap::identity(),
    });
    let mut engine = NativeEngine::new(
        EngineConfig::default(),
        Arc::new(EffectRegistry::with_builtin()),
        opener,
        CpalBackend::new(),
    );
    engine.load(&spec).unwrap();
    engine.play().unwrap();
    std::thread::sleep(Duration::from_millis(1_200));
    let health = engine.health();
    eprintln!("{health:?}");
    assert!(health.position.0 > 40_000, "position {}", health.position.0);
    assert!(health.dsp_load < 0.5, "dsp load {}", health.dsp_load);
}
