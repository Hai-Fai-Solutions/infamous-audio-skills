//! Stress run (reports only): 24 stereo stems with three effects each, a master effect and the
//! safety limiter, played through the fake device with a 128-frame buffer at 48 kHz in real time.
//!
//! Target (engine spec section 6): p99 callback time at most 50 % of the 2.67 ms budget and no
//! xruns in 60 s. Set `STRESS_SECONDS` to shorten the run.

// A bench is not test code for `clippy.toml`: it reports on stdout and stops on setup failures.
#![allow(clippy::expect_used, clippy::print_stdout)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use infamous_adapter_engine::{
    EffectRegistry, EngineConfig, FakeBackend, MemorySourceOpener, NativeEngine,
};
use infamous_application::{AudioEngine, SourceOpener};
use infamous_domain::{
    BusId, CacheKey, Channels, EffectKind, EffectSlot, GraphSpec, LoopRegion, SlotId, StemId,
    StemMix, StemSpec, TimeMap,
};
use infamous_units::{FrameCount, SampleRate};

const RATE: u32 = 48_000;
const BUFFER: usize = 128;
const STEMS: u32 = 24;
const LOOP_FRAMES: u64 = 10 * RATE as u64;

fn slot(id: u32, kind: &str, params: &[(&str, f32)]) -> EffectSlot {
    EffectSlot {
        id: SlotId(id),
        kind: EffectKind(kind.to_owned()),
        bypassed: false,
        state: None,
        params: params
            .iter()
            .map(|(k, v)| ((*k).to_owned(), *v))
            .collect::<BTreeMap<_, _>>(),
    }
}

fn main() {
    let seconds: u64 = std::env::var("STRESS_SECONDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let mut opener = MemorySourceOpener::new();
    let mut spec = GraphSpec::new(SampleRate(RATE));
    for i in 0..STEMS {
        let key = CacheKey(format!("stem-{i}"));
        let data: Vec<f32> = (0..LOOP_FRAMES as usize * 2)
            .map(|n| 0.05 * ((n as f32 * 0.001 * (1.0 + i as f32 * 0.05)).sin()))
            .collect();
        opener.insert(key.clone(), Channels::Stereo, SampleRate(RATE), data);
        spec.stems.push(StemSpec {
            id: StemId(i),
            name: format!("stem {i}"),
            source: key,
            channels: Channels::Stereo,
            frames: FrameCount(LOOP_FRAMES),
            output: BusId::Master,
            mix: StemMix {
                pan: (i as f32 / STEMS as f32) * 2.0 - 1.0,
                ..StemMix::default()
            },
            input_slots: vec![slot(i * 10, "gain", &[("db", -1.0)])],
            insert_slots: vec![
                slot(i * 10 + 1, "lowpass", &[("hz", 8_000.0), ("q", 0.7)]),
                slot(i * 10 + 2, "gain", &[("db", -2.0)]),
            ],
            time_map: TimeMap::identity(),
        });
    }
    spec.master.slots = vec![slot(10_000, "lowpass", &[("hz", 16_000.0), ("q", 0.7)])];

    let backend = FakeBackend::new(vec![RATE], RATE);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener);
    let config = EngineConfig {
        buffer_frames: BUFFER as u32,
        ..EngineConfig::default()
    };
    let mut engine = NativeEngine::new(
        config,
        Arc::new(EffectRegistry::with_builtin()),
        opener,
        backend.clone(),
    );
    engine.load(&spec).expect("load");
    engine
        .set_loop(LoopRegion::new(FrameCount(0), FrameCount(LOOP_FRAMES)).ok())
        .expect("loop");
    engine.play().expect("play");

    let warmup = Instant::now();
    while backend.drive(BUFFER).iter().all(|v| *v == 0.0) {
        assert!(
            warmup.elapsed() < Duration::from_secs(10),
            "the engine never produced sound"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    let budget = Duration::from_secs_f64(BUFFER as f64 / f64::from(RATE));
    let callbacks = seconds * u64::from(RATE) / BUFFER as u64;
    let mut times = Vec::with_capacity(callbacks as usize);
    let mut deadline = Instant::now();
    for _ in 0..callbacks {
        let started = Instant::now();
        let out = backend.drive(BUFFER);
        times.push(started.elapsed());
        assert_eq!(out.len(), BUFFER * 2);
        deadline += budget;
        if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    times.sort();
    let at = |q: f64| times[((times.len() as f64 * q) as usize).min(times.len() - 1)];
    let health = engine.health();
    println!(
        "stems: {STEMS}, effects per stem: 3, buffer: {BUFFER} frames at {RATE} Hz, duration: {seconds} s"
    );
    println!("budget: {:?}", budget);
    println!(
        "callback p50: {:?}  p99: {:?}  max: {:?}",
        at(0.5),
        at(0.99),
        times[times.len() - 1]
    );
    println!(
        "p99 load: {:.1} % of the budget (target <= 50 %)",
        at(0.99).as_secs_f64() / budget.as_secs_f64() * 100.0
    );
    println!("xruns: {}  underruns: {}", health.xruns, health.underruns);
}
