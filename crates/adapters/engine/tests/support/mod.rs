//! Helpers shared by the integration tests that need a real CLAP plugin.

#![allow(dead_code, clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

/// Builds `package` (a workspace crate with a `cdylib` target) once per test binary and returns
/// the path of the shared library. Cargo's own JSON output names the file, so a custom target
/// directory or the platform's file extension need no special handling.
pub fn plugin_library(package: &str) -> PathBuf {
    static BUILT: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    let mut built = BUILT
        .get_or_init(Mutex::default)
        .lock()
        .expect("plugin build lock");
    if let Some(path) = built.get(package) {
        return path.clone();
    }
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["build", "--quiet", "--message-format=json", "-p", package])
        .output()
        .expect("run cargo build");
    assert!(
        output.status.success(),
        "building {package} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact")
        .filter(|m| {
            m["package_id"]
                .as_str()
                .is_some_and(|id| id.contains(package))
        })
        .flat_map(|m| m["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(PathBuf::from))
        .find(|f| {
            matches!(
                f.extension().and_then(|e| e.to_str()),
                Some("so" | "dylib" | "dll")
            )
        })
        .unwrap_or_else(|| panic!("{package} produced no shared library"));
    built.insert(package.to_owned(), path.clone());
    path
}

/// The compressor plugin library.
pub fn compressor() -> PathBuf {
    plugin_library("infamous-plugin-compressor")
}

/// The test fixture plugin library (gain, latency, failure switch).
pub fn fixture() -> PathBuf {
    plugin_library("infamous-plugin-fixture")
}

use infamous_application::{LocateError, PluginLocation, PluginLocator};
use infamous_domain::PluginId;

/// Resolves a plugin id straight to the built cdylib of the corresponding workspace plugin, so
/// the host tests load the real plugins without going through the filesystem catalog.
pub struct PathLocator;

impl PathLocator {
    /// A locator that knows the compressor and the test fixture.
    pub fn with_test_plugins() -> Self {
        Self
    }
}

impl PluginLocator for PathLocator {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        let path = match id.0.as_str() {
            COMPRESSOR_ID => compressor(),
            FIXTURE_ID => fixture(),
            _ => return Err(LocateError::NotInstalled(id.clone())),
        };
        Ok(PluginLocation {
            path,
            // Every workspace crate takes its version from `[workspace.package]`, so this
            // compile-time version is also the version of the freshly built plugin.
            version: env!("CARGO_PKG_VERSION").to_owned(),
        })
    }
}

/// CLAP id of the compressor plugin (`plugins/compressor`).
pub const COMPRESSOR_ID: &str = "com.hai-fai.infamous.compressor";

/// CLAP id of the test fixture plugin (`plugins/test-fixture`).
pub const FIXTURE_ID: &str = "com.hai-fai.infamous.test-fixture";

use std::sync::Arc;
use std::time::{Duration, Instant};

use infamous_adapter_engine::{
    ClapEffectResolver, EffectRegistry, EngineConfig, FakeBackend, MemorySourceOpener, NativeEngine,
};
use infamous_application::SourceOpener;
use infamous_domain::{
    BusId, CacheKey, Channels, EffectKind, EffectSlot, GraphSpec, SlotId, StemId, StemMix,
    StemSpec, TimeMap,
};
use infamous_units::{FrameCount, SampleRate};

/// The project rate of the engine tests.
pub const RATE: SampleRate = SampleRate(48_000);

/// An engine over a fake device whose effect registry can host the test plugins.
pub fn engine(
    sources: Vec<(&str, Channels, Vec<f32>)>,
    backend: &FakeBackend,
) -> NativeEngine<FakeBackend> {
    let mut opener = MemorySourceOpener::new();
    for (key, channels, samples) in sources {
        opener.insert(CacheKey(key.to_owned()), channels, RATE, samples);
    }
    let opener: Arc<dyn SourceOpener> = Arc::new(opener);
    let mut registry = EffectRegistry::with_builtin();
    registry.register_resolver(
        "clap:",
        Arc::new(ClapEffectResolver::new(Arc::new(
            PathLocator::with_test_plugins(),
        ))),
    );
    NativeEngine::new(
        EngineConfig::default(),
        Arc::new(registry),
        opener,
        backend.clone(),
    )
}

/// A mono stem reading source `key`, panned to `pan`.
pub fn mono_stem(id: u32, key: &str, frames: u64, pan: f32) -> StemSpec {
    StemSpec {
        id: StemId(id),
        name: format!("stem {id}"),
        source: CacheKey(key.to_owned()),
        channels: Channels::Mono,
        frames: FrameCount(frames),
        output: BusId::Master,
        mix: StemMix {
            pan,
            ..StemMix::default()
        },
        input_slots: vec![],
        insert_slots: vec![],
        time_map: TimeMap::identity(),
    }
}

/// A graph of `stems` at the project rate.
pub fn graph(stems: Vec<StemSpec>) -> GraphSpec {
    let mut graph = GraphSpec::new(RATE);
    graph.stems = stems;
    graph
}

/// A plugin effect slot without saved state.
pub fn plugin_slot(id: u32, plugin: &str) -> EffectSlot {
    EffectSlot {
        id: SlotId(id),
        kind: EffectKind::clap(&infamous_domain::PluginId(plugin.to_owned())),
        bypassed: false,
        params: std::collections::BTreeMap::new(),
        state: None,
    }
}

/// Runs the device callback until the output is not silent (the readers fill asynchronously).
pub fn drive_until_sound(backend: &FakeBackend, frames: usize) -> Vec<f32> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let out = backend.drive(frames);
        if out.iter().any(|v| *v != 0.0) {
            return out;
        }
        assert!(Instant::now() < deadline, "the engine stayed silent");
        std::thread::sleep(Duration::from_millis(2));
    }
}
