//! Stress run (reports only): 24 stereo stems with three effects each, a master effect and the
//! safety limiter, played through the fake device with a 128-frame buffer at 48 kHz in real time.
//!
//! Target (engine spec section 6): p99 callback time at most 50 % of the 2.67 ms budget and no
//! xruns in 60 s. Set `STRESS_SECONDS` to shorten the run. Set `STRESS_PLUGINS` (default 6, `0` for
//! none) to insert that many first-party compressors, built in release, on the first stems.

// A bench is not test code for `clippy.toml`: it reports on stdout and stops on setup failures.
#![allow(clippy::expect_used, clippy::print_stdout)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use infamous_adapter_engine::{
    ClapEffectResolver, EffectRegistry, EngineConfig, EngineEvent, FakeBackend, MemorySourceOpener,
    NativeEngine,
};
use infamous_application::{AudioEngine, LocateError, PluginLocation, PluginLocator, SourceOpener};
use infamous_domain::{
    BusId, CacheKey, Channels, EffectKind, EffectSlot, GraphSpec, LoopRegion, PluginId, SlotId,
    StemId, StemMix, StemSpec, TimeMap,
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

const COMPRESSOR_ID: &str = "com.hai-fai.infamous.compressor";

/// Builds the compressor plugin in release mode and returns the shared library. The bench
/// profile is optimised; a debug plugin would make the numbers meaningless.
fn build_release_compressor() -> PathBuf {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args([
            "build",
            "--release",
            "--quiet",
            "--message-format=json",
            "-p",
            "infamous-plugin-compressor",
        ])
        .output()
        .expect("run cargo build");
    assert!(
        output.status.success(),
        "building the compressor failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact")
        .filter(|m| {
            m["package_id"]
                .as_str()
                .is_some_and(|id| id.contains("infamous-plugin-compressor"))
        })
        .flat_map(|m| m["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(PathBuf::from))
        .find(|f| {
            matches!(
                f.extension().and_then(|e| e.to_str()),
                Some("so" | "dylib" | "dll")
            )
        })
        .expect("the compressor produced no shared library")
}

/// Answers only for the compressor, with the library built above.
struct CompressorLocator(PathBuf);

impl PluginLocator for CompressorLocator {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        if id.0 == COMPRESSOR_ID {
            Ok(PluginLocation {
                path: self.0.clone(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
            })
        } else {
            Err(LocateError::NotInstalled(id.clone()))
        }
    }
}

fn main() {
    let seconds: u64 = std::env::var("STRESS_SECONDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let plugins: u32 = std::env::var("STRESS_PLUGINS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6)
        .min(STEMS);
    let mut opener = MemorySourceOpener::new();
    let mut spec = GraphSpec::new(SampleRate(RATE));
    for i in 0..STEMS {
        let key = CacheKey(format!("stem-{i}"));
        let data: Vec<f32> = (0..LOOP_FRAMES as usize * 2)
            .map(|n| 0.05 * ((n as f32 * 0.001 * (1.0 + i as f32 * 0.05)).sin()))
            .collect();
        opener.insert(key.clone(), Channels::Stereo, SampleRate(RATE), data);
        let mut stem = StemSpec {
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
        };
        if i < plugins {
            stem.insert_slots.push(EffectSlot {
                id: SlotId(i * 10 + 3),
                kind: EffectKind::clap(&PluginId(COMPRESSOR_ID.to_owned())),
                bypassed: false,
                state: None,
                params: BTreeMap::new(),
            });
        }
        spec.stems.push(stem);
    }
    spec.master.slots = vec![slot(10_000, "lowpass", &[("hz", 16_000.0), ("q", 0.7)])];

    let backend = FakeBackend::new(vec![RATE], RATE);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener);
    let config = EngineConfig {
        buffer_frames: BUFFER as u32,
        ..EngineConfig::default()
    };
    let mut registry = EffectRegistry::with_builtin();
    if plugins > 0 {
        let library = build_release_compressor();
        registry.register_resolver(
            "clap:",
            Arc::new(ClapEffectResolver::new(Arc::new(CompressorLocator(
                library,
            )))),
        );
    }
    let mut engine = NativeEngine::new(config, Arc::new(registry), opener, backend.clone());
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
    println!("plugin effects: {plugins}");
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
    let failures = engine
        .poll()
        .iter()
        .filter(|event| matches!(event, EngineEvent::PluginProcessFailures { .. }))
        .count();
    assert_eq!(failures, 0, "a plugin failed during the stress run");
}
