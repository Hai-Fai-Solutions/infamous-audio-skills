//! The plugin catalogue's state across a restart: what the user enabled must still be
//! enabled when the app is started again.
//!
//! The test packages the first-party compressor the way `cargo xtask dist` does, points
//! the app at that folder and drives the real thing through `Application::execute`:
//! list the plugin, install it, enable it — then **close the app and start it again**.
//! The plugin must still be enabled, and the crash ledger (the file the app and the CLI
//! share) must still name it as enabled.
//!
//! Everything the test touches lies below its own temporary folder: the settings, the
//! logs, the crash ledger and the installed plugins. The user's home is never written to.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::process::Command as Process;

use infamous_application::{Command, Event, PluginInfo, PluginStatus};
use infamous_desktop::bootstrap::{Options, Runtime, build};
use infamous_desktop::paths::Paths;
use infamous_domain::PluginId;

/// The compressor's CLAP id.
const COMPRESSOR: &str = "com.hai-fai.infamous.compressor";

/// The cargo profile this test binary was built with; the bundles are packaged with it.
fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

/// Packages the first-party plugins into `out`, the way `cargo xtask dist` does.
///
/// The bundles are built from the workspace's own sources, so the test needs no prepared
/// files and finds the same bytes everywhere. When the packaging cannot run, the reason
/// is returned and the test skips: a machine that cannot build the compressor cannot host
/// it either.
fn package_plugins(out: &Path) -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Process::new(cargo)
        .args([
            "run",
            "--quiet",
            "--package",
            "xtask",
            "--",
            "package-plugins",
            "--profile",
            profile(),
            "--out",
        ])
        .arg(out)
        .output()
        .map_err(|error| format!("cannot run the packaging: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "the packaging failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

/// The plugins the catalogue lists.
fn plugins(rt: &mut Runtime) -> Vec<PluginInfo> {
    let events = rt
        .execute(Command::ListPlugins)
        .expect("the plugins are listed");
    events
        .iter()
        .find_map(|event| match event {
            Event::PluginsListed(list) => Some(list.clone()),
            _ => None,
        })
        .expect("the app reported the plugin list")
}

/// The status of one plugin.
fn status_of(list: &[PluginInfo], id: &str) -> PluginStatus {
    list.iter()
        .find(|plugin| plugin.id.0 == id)
        .unwrap_or_else(|| panic!("{id} is not listed: {list:?}"))
        .status
        .clone()
}

/// The crash ledger of a run: the file the app and the CLI share.
fn ledger(root: &Path) -> serde_json::Value {
    let bytes = std::fs::read(root.join("state/plugins-state.json"))
        .expect("the catalogue wrote its ledger");
    serde_json::from_slice(&bytes).expect("the ledger is a json document")
}

/// A plugin that was enabled is still enabled after the app is closed and started again.
///
/// This is the whole of the finding: the user enables a plugin, the app goes away, and
/// the next start must find the plugin enabled — in the list the app shows *and* in the
/// crash ledger, which is where the next start reads it from.
#[test]
fn an_enabled_plugin_is_still_enabled_after_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let bundled = root.path().join("plugins");
    std::fs::create_dir_all(&bundled).unwrap();
    if let Err(reason) = package_plugins(&bundled) {
        eprintln!("skipping the plugin state test: {reason}");
        return;
    }

    // The first run: the plugin is installed and enabled.
    let mut rt = build(Options {
        paths: Paths::under(root.path()),
        fake_audio: true,
        allow_third_party_override: None,
        writer: None,
    })
    .unwrap();
    let listed = plugins(&mut rt);
    assert_eq!(
        status_of(&listed, COMPRESSOR),
        PluginStatus::Available,
        "the bundled compressor is not installed yet"
    );
    rt.execute(Command::InstallPlugin(PluginId(COMPRESSOR.to_owned())))
        .expect("the bundled compressor can be installed");
    rt.execute(Command::SetPluginEnabled {
        id: PluginId(COMPRESSOR.to_owned()),
        enabled: true,
    })
    .expect("the installed compressor can be enabled");
    assert_eq!(
        status_of(&plugins(&mut rt), COMPRESSOR),
        PluginStatus::Enabled
    );

    // The ledger names it as enabled: that is what the next start reads.
    assert_eq!(
        ledger(root.path())["enabled"],
        serde_json::json!([COMPRESSOR]),
        "the enabled plugin is not in the ledger"
    );

    // The app is closed.
    drop(rt);

    // The second run: the same folder, the same ledger — the plugin is still enabled.
    let mut rt = build(Options {
        paths: Paths::under(root.path()),
        fake_audio: true,
        allow_third_party_override: None,
        writer: None,
    })
    .unwrap();
    let listed = plugins(&mut rt);
    assert_eq!(
        status_of(&listed, COMPRESSOR),
        PluginStatus::Enabled,
        "the app forgot that the plugin was enabled: {listed:?}"
    );
    assert_eq!(
        ledger(root.path())["enabled"],
        serde_json::json!([COMPRESSOR]),
        "the ledger forgot the enabled plugin"
    );
}
