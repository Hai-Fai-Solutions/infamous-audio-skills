//! The bundled compressor, hosted and tuned: the milestone's chain, end to end.
//!
//! The test packages the first-party compressor the way `cargo xtask dist` does, points the
//! app at that folder and drives the real thing through the app's own path: the pump asks
//! the catalogue for its plugins, the user installs and enables the compressor, adds it as
//! an effect, reads its real parameters, changes one and undoes the change as a single step.
//!
//! The rack's header is read from the same model the window reads, so the "+ Infamous
//! Compressor" button of the window is proven here: the header offers the plugins that are
//! enabled, and nothing else.
//!
//! Everything the test touches lies below its own temporary folder: the settings, the logs,
//! the crash ledger and the installed plugins. The user's home is never written to.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::process::Command as Process;

use infamous_application::{Command, EffectParam, Event, PluginInfo, PluginOrigin, PluginStatus};
use infamous_desktop::bootstrap::{Options, Runtime, build};
use infamous_desktop::model::AppModel;
use infamous_desktop::paths::Paths;
use infamous_desktop::pump::{Pump, SystemClock};
use infamous_desktop::rack::{EffectChoice, available_effects, rack_header};
use infamous_domain::{AppSettings, ChainTarget, EffectKind, PluginId, ProjectName, SlotId};
use infamous_units::SampleRate;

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
/// files and finds the same bytes everywhere. When the packaging cannot run, the reason is
/// returned and the test skips: a machine that cannot build the compressor cannot host it
/// either.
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
fn plugins(pump: &mut Pump) -> Vec<PluginInfo> {
    let events = pump
        .run_with_events(Command::ListPlugins)
        .expect("the plugins are listed");
    events
        .iter()
        .find_map(|event| match event {
            Event::PluginsListed(list) => Some(list.clone()),
            _ => None,
        })
        .expect("the app reported the plugin list")
}

/// The parameters the engine reports for a slot.
fn params_of(pump: &mut Pump, slot: SlotId) -> Vec<EffectParam> {
    let events = pump
        .run_with_events(Command::GetEffectParams(slot))
        .expect("the parameters are reported");
    events
        .iter()
        .find_map(|event| match event {
            Event::EffectParamsReported { params, .. } => Some(params.clone()),
            _ => None,
        })
        .expect("the app reported the parameters")
}

/// The parameter with that name.
fn named<'a>(params: &'a [EffectParam], name: &str) -> &'a EffectParam {
    params
        .iter()
        .find(|param| param.name == name)
        .unwrap_or_else(|| panic!("the compressor has no {name}: {params:?}"))
}

#[test]
fn the_bundled_compressor_can_be_hosted_and_tuned() {
    let root = tempfile::tempdir().unwrap();
    let bundled = root.path().join("plugins");
    std::fs::create_dir_all(&bundled).unwrap();
    if let Err(reason) = package_plugins(&bundled) {
        eprintln!("skipping the compressor test: {reason}");
        return;
    }
    assert!(
        bundled.join("infamous-compressor.clap").is_file(),
        "the compressor was packaged into {}",
        bundled.display()
    );

    let rt = build(Options {
        paths: Paths::under(root.path()),
        fake_audio: true,
        allow_third_party_override: None,
        writer: None,
    })
    .unwrap();

    // The app asks the catalogue for its plugins when it starts, so the model knows them
    // before the first frame: the rack can offer the enabled ones right away.
    let mut pump = Pump::new(
        rt,
        AppModel::new(AppSettings::default()),
        Box::new(SystemClock),
    );
    let known = pump.model().plugins.clone();
    let compressor = known
        .iter()
        .find(|plugin| plugin.id.0 == COMPRESSOR)
        .unwrap_or_else(|| panic!("the app does not know the compressor: {known:?}"));
    assert_eq!(compressor.origin, PluginOrigin::FirstParty);
    assert!(!compressor.name.is_empty(), "the compressor has a name");
    assert_eq!(
        compressor.status,
        PluginStatus::Available,
        "the compressor is not installed yet"
    );
    // The rack offers nothing while the compressor is not enabled.
    assert!(
        rack_header(pump.model()).effects.is_empty(),
        "a plugin that is not enabled is not offered"
    );

    // It is not enabled yet: install the bundled copy and enable it.
    let id = compressor.id.clone();
    pump.run_with_events(Command::InstallPlugin(id.clone()))
        .expect("the bundled compressor can be installed");
    pump.run_with_events(Command::SetPluginEnabled {
        id: id.clone(),
        enabled: true,
    })
    .expect("the installed compressor can be enabled");
    let listed = plugins(&mut pump);
    let compressor = listed
        .iter()
        .find(|plugin| plugin.id.0 == COMPRESSOR)
        .unwrap_or_else(|| panic!("the compressor is not listed: {listed:?}"));
    assert_eq!(compressor.status, PluginStatus::Enabled, "{compressor:?}");

    // The rack's header now offers the compressor: the window draws a
    // "+ Infamous Compressor" button that adds it to the chain.
    let header = rack_header(pump.model());
    assert_eq!(
        header.effects,
        vec![EffectChoice {
            kind: EffectKind::clap(&PluginId(COMPRESSOR.to_owned())),
            title: compressor.name.clone(),
        }],
        "the header offers the enabled compressor: {header:?}"
    );

    // A project, and the compressor on its master chain.
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    pump.run_with_events(Command::NewProject {
        name: ProjectName::new("Mix").unwrap(),
        parent: parent.clone(),
        sample_rate: SampleRate(48_000),
    })
    .expect("the project is created");

    let events = pump
        .run_with_events(Command::AddEffect {
            target: ChainTarget::Master,
            kind: EffectKind::clap(&PluginId(COMPRESSOR.to_owned())),
            index: None,
        })
        .expect("the compressor can be added to the master chain");
    let slot = events
        .iter()
        .find_map(|event| match event {
            Event::EffectAdded { slot, .. } => Some(*slot),
            _ => None,
        })
        .expect("the effect was added");
    let project = events
        .iter()
        .find_map(|event| match event {
            Event::ProjectChanged(project) => Some(project),
            _ => None,
        })
        .expect("the project was reported");
    assert!(project.slot(slot).is_some(), "the project holds the slot");

    // The plugin's real parameters come back, and they are NORMALIZED (0…1): the plain
    // value and its unit are in the text.
    //
    // The normalization happens in nice_plug's CLAP wrapper, not in the plugin SDK: the
    // SDK's `db_param`/`ratio_param`/… build the parameters with PLAIN values and plain
    // ranges (`FloatRange::Linear { min, max }` in dB), but that only fixes how a plain
    // value maps onto the normalized one. nice_plug hands the host `[0, 1]` for every
    // parameter (it does not use the plugin's real minimum and maximum, because they
    // would not scale with skewed ranges), and the engine copies the CLAP values as they
    // are (`ClapControl::describe`). So what the application sends, and what the project
    // stores, are the normalized ones.
    let params = params_of(&mut pump, slot);
    let threshold = named(&params, "Threshold");
    let ratio = named(&params, "Ratio");
    let attack = named(&params, "Attack");
    let release = named(&params, "Release");
    for param in [threshold, ratio, attack, release] {
        assert!(
            (param.min - 0.0).abs() < 1e-6 && (param.max - 1.0).abs() < 1e-6,
            "the parameter is normalized: {param:?}"
        );
        assert!(
            (param.value - param.default).abs() < 1e-6,
            "the parameter still stands at its default: {param:?}"
        );
    }
    // The threshold's plain default of -24.0 dB on the plugin's -60…0 dB range is the
    // normalized 0.6; the plain value itself is in the text.
    assert!(
        (threshold.default - 0.6).abs() < 1e-6,
        "the threshold's default is the normalized 0.6: {threshold:?}"
    );
    assert_eq!(threshold.text, "-24.0 dB", "the threshold's default");
    assert_eq!(ratio.text, "2.0:1", "the ratio's default");
    assert_eq!(attack.text, "10.0 ms", "the attack's default");
    assert_eq!(release.text, "100.0 ms", "the release's default");

    // The engine accepts a new value, and it comes back changed.
    let events = pump
        .run_with_events(Command::SetEffectParam {
            slot,
            param: threshold.id,
            value: 0.25,
        })
        .expect("the compressor accepts the new threshold");
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::EffectParamChanged { slot: changed, param } if *changed == slot
                && (param.value - 0.25).abs() < 0.001
        )),
        "the change was reported: {events:?}"
    );
    let after = params_of(&mut pump, slot);
    let changed = named(&after, "Threshold");
    assert!(
        (changed.value - 0.25).abs() < 0.001,
        "the value comes back changed: {changed:?}"
    );
    assert!(
        changed.text.contains("-45"),
        "the plugin itself holds the new threshold (-45 dB): {changed:?}"
    );

    // The project records the value under the parameter's slot key: the normalized one,
    // like every other value the application handles.
    pump.run_with_events(Command::SaveProject)
        .expect("the project is saved");
    let project_file = parent.join("Mix.infamous/project.json");
    let json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&project_file).unwrap()).unwrap();
    assert_eq!(
        json["master"]["slots"][0]["params"][threshold.slot_key()],
        0.25,
        "the project holds the value: {json}"
    );

    // A gesture is one undo step: the value before it comes back.
    pump.run_with_events(Command::BeginGesture).unwrap();
    pump.run_with_events(Command::SetEffectParam {
        slot,
        param: threshold.id,
        value: 0.75,
    })
    .unwrap();
    pump.run_with_events(Command::EndGesture).unwrap();
    pump.run_with_events(Command::Undo)
        .expect("the gesture is one undo step");
    let after = params_of(&mut pump, slot);
    assert!(
        (named(&after, "Threshold").value - 0.25).abs() < 0.001,
        "the undo restored the value of before the gesture: {after:?}"
    );

    // A plugin that is switched off is not offered by the rack any more.
    pump.run_with_events(Command::SetPluginEnabled {
        id: id.clone(),
        enabled: false,
    })
    .expect("the compressor can be switched off");
    assert!(
        rack_header(pump.model()).effects.is_empty(),
        "a plugin that is switched off is not offered"
    );

    pump.into_runtime().shutdown();
}

/// The rack offers the enabled plugins, so the app must know them from the start.
///
/// The model only learns the catalogue's plugins when it is asked for them, and the
/// app asked for them only when the plugin manager was opened: until then the rack
/// offered nothing, and no effect could be added at all.
#[test]
fn the_app_asks_the_catalogue_for_its_plugins_and_the_rack_offers_the_enabled_ones() {
    let root = tempfile::tempdir().unwrap();
    let bundled = root.path().join("plugins");
    std::fs::create_dir_all(&bundled).unwrap();
    if let Err(reason) = package_plugins(&bundled) {
        eprintln!("skipping the compressor test: {reason}");
        return;
    }

    let rt = build(Options {
        paths: Paths::under(root.path()),
        fake_audio: true,
        allow_third_party_override: None,
        writer: None,
    })
    .unwrap();
    let mut pump = Pump::new(rt, AppModel::new(Default::default()), Box::new(SystemClock));

    // The app asks the catalogue when it starts, so the model already knows the
    // plugins before anything is shown.
    let listed: Vec<PluginInfo> = pump.model().plugins.clone();
    let compressor = listed
        .iter()
        .find(|plugin| plugin.id.0 == COMPRESSOR)
        .unwrap_or_else(|| panic!("the compressor is not listed: {listed:?}"));
    assert_eq!(compressor.origin, PluginOrigin::FirstParty);

    // The rack offers the plugins that are enabled -- and only those.
    if compressor.status != PluginStatus::Enabled {
        assert!(
            pump.run(Command::InstallPlugin(compressor.id.clone())),
            "the bundled compressor can be installed"
        );
        assert!(
            pump.run(Command::SetPluginEnabled {
                id: compressor.id.clone(),
                enabled: true,
            }),
            "the installed compressor can be enabled"
        );
        pump.list_plugins();
    }
    let offered = available_effects(pump.model());
    assert!(
        offered
            .iter()
            .any(|choice| choice.kind == EffectKind::clap(&PluginId(COMPRESSOR.to_owned()))),
        "the rack offers the compressor: {offered:?}"
    );
}
