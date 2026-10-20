//! Layer rules for the Rust workspace (architecture spec, section 1).
//!
//! Cargo only prevents dependency cycles; these rules also forbid edges that point outward.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Architectural layer of a crate, derived from its directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// `crates/units`
    Units,
    /// `crates/domain`
    Domain,
    /// `crates/dsp`
    Dsp,
    /// `crates/mir`
    Mir,
    /// `crates/application`
    Application,
    /// `crates/adapters/*`
    Adapter,
    /// `crates/ui-kit`
    UiKit,
    /// `crates/plugin-sdk`
    PluginSdk,
    /// `apps/*` (composition roots)
    App,
    /// `plugins/*`
    Plugin,
    /// `xtask`
    Tool,
}

impl Layer {
    /// Every layer variant, in the order they are declared.
    #[allow(dead_code)] // Used by unit tests; kept public as the produced interface.
    pub const ALL: [Layer; 11] = [
        Layer::Units,
        Layer::Domain,
        Layer::Dsp,
        Layer::Mir,
        Layer::Application,
        Layer::Adapter,
        Layer::PluginSdk,
        Layer::UiKit,
        Layer::App,
        Layer::Plugin,
        Layer::Tool,
    ];

    /// Classifies a crate by its directory relative to the workspace root.
    pub fn of(relative_dir: &Path) -> Option<Self> {
        let parts: Vec<&str> = relative_dir.iter().filter_map(|p| p.to_str()).collect();
        match parts.as_slice() {
            ["crates", "units"] => Some(Self::Units),
            ["crates", "domain"] => Some(Self::Domain),
            ["crates", "dsp"] => Some(Self::Dsp),
            ["crates", "mir"] => Some(Self::Mir),
            ["crates", "application"] => Some(Self::Application),
            ["crates", "adapters", _] => Some(Self::Adapter),
            ["crates", "ui-kit"] => Some(Self::UiKit),
            ["crates", "plugin-sdk"] => Some(Self::PluginSdk),
            ["apps", _] => Some(Self::App),
            ["plugins", _] => Some(Self::Plugin),
            ["xtask"] => Some(Self::Tool),
            _ => None,
        }
    }

    /// Whether a crate in this layer may depend on a crate in `target`.
    pub fn may_depend_on(self, target: Self) -> bool {
        match self {
            Self::Units | Self::UiKit | Self::Tool => false,
            Self::Domain | Self::Dsp => target == Self::Units,
            Self::Mir => matches!(target, Self::Units | Self::Dsp),
            Self::Application => {
                matches!(target, Self::Units | Self::Domain | Self::Dsp | Self::Mir)
            }
            Self::Adapter => matches!(
                target,
                Self::Units | Self::Application | Self::Domain | Self::Dsp | Self::Mir
            ),
            Self::App => target != Self::Tool,
            Self::PluginSdk => matches!(target, Self::Units | Self::Dsp),
            Self::Plugin => matches!(
                target,
                Self::Units | Self::Dsp | Self::UiKit | Self::PluginSdk
            ),
        }
    }
}

/// One workspace crate with its path dependencies (by package name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crate {
    /// Package name.
    pub name: String,
    /// Directory relative to the workspace root.
    pub dir: PathBuf,
    /// Names of dependencies that are referenced by path.
    pub path_deps: Vec<String>,
    /// Names of every dependency, whatever its kind or source (crates.io, git or path).
    pub dependencies: Vec<String>,
}

/// The crates of the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    /// All workspace member crates.
    pub crates: Vec<Crate>,
}

/// A broken layer rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    /// The crate's directory maps to no layer.
    Unclassified {
        /// Package name.
        krate: String,
        /// Directory relative to the workspace root.
        dir: PathBuf,
    },
    /// A dependency edge the layer table does not allow.
    ForbiddenEdge {
        /// Depending crate.
        from: String,
        /// Its layer.
        from_layer: Layer,
        /// Dependency.
        to: String,
        /// Its layer.
        to_layer: Layer,
    },
    /// A path dependency on a crate that is not a workspace member.
    UnknownPathDependency {
        /// Depending crate.
        krate: String,
        /// The unknown dependency.
        dependency: String,
    },
    /// A crate below the adapters depends on a plugin-format crate (`clack-*`, `nice-plug*`).
    ForbiddenExternal {
        /// Depending crate.
        krate: String,
        /// Its layer.
        layer: Layer,
        /// The dependency.
        dependency: String,
    },
    /// A UI-toolkit crate is used outside the UI layer and the apps.
    UiToolkitOutsideUi {
        /// Depending crate.
        krate: String,
        /// Its layer.
        layer: Layer,
        /// The UI-toolkit dependency.
        dependency: String,
    },
    /// `crates/ui-kit` depends on the `vizia` umbrella crate instead of `vizia_core` (spec U6).
    UiKitUsesUmbrella {
        /// Depending crate.
        krate: String,
    },
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unclassified { krate, dir } => write!(
                f,
                "{krate} ({}) is in no known layer directory (crates/*, crates/adapters/*, apps/*, plugins/*)",
                dir.display()
            ),
            Self::ForbiddenEdge {
                from,
                from_layer,
                to,
                to_layer,
            } => {
                write!(
                    f,
                    "{from} ({from_layer:?}) must not depend on {to} ({to_layer:?})"
                )
            }
            Self::UnknownPathDependency { krate, dependency } => {
                write!(
                    f,
                    "{krate} has a path dependency on {dependency}, which is not a workspace member"
                )
            }
            Self::ForbiddenExternal {
                krate,
                layer,
                dependency,
            } => write!(
                f,
                "{krate} ({layer:?}) must not depend on {dependency}: plugin formats are the adapters' business"
            ),
            Self::UiToolkitOutsideUi {
                krate,
                layer,
                dependency,
            } => write!(
                f,
                "{krate} ({layer:?}) must not depend on {dependency}: UI toolkits belong in ui-kit and the apps"
            ),
            Self::UiKitUsesUmbrella { krate } => write!(
                f,
                "{krate} (UiKit) must not depend on vizia: use vizia_core directly (spec U6)"
            ),
        }
    }
}

/// The layers whose crates must stay free of plugin-format libraries.
fn knows_no_plugin_format(layer: Layer) -> bool {
    matches!(
        layer,
        Layer::Units | Layer::Domain | Layer::Dsp | Layer::Mir | Layer::Application
    )
}

/// CLAP host/plugin frameworks: `clack-*` (hosting) and `nice-plug*`/`nih-plug*` (plugins).
fn is_plugin_format_crate(name: &str) -> bool {
    name.starts_with("clack-") || name.starts_with("nice-plug") || name.starts_with("nih-plug")
}

/// UI-toolkit crates: Vizia, Skia, winit, AccessKit and baseview.
fn is_ui_toolkit_crate(name: &str) -> bool {
    name.starts_with("vizia")
        || name.starts_with("skia")
        || name.starts_with("winit")
        || name.starts_with("accesskit")
        || name.starts_with("baseview")
}

/// Whether a direct dependency on `dependency` is allowed for `layer` under the UI-toolkit rule.
///
/// `Layer::UiKit` may use `vizia_core` (spec U6) and `accesskit`. AccessKit is not a rendering
/// toolkit: it is the accessibility data model `vizia_core` itself depends on, and the widgets must
/// name `accesskit::ActionRequest`/`ActionData` to answer a screen reader's actions (review I3,
/// decisions D5 and the Task 14 amendment). `Layer::App` may use any UI toolkit.
/// `Layer::Plugin` may use the route verified by EDITOR-SPIKE.md: the `vizia` umbrella crate with
/// the `baseview` feature, plus `vizia_baseview` directly; everything else is forbidden.
fn ui_toolkit_allowed(layer: Layer, dependency: &str) -> bool {
    match layer {
        Layer::UiKit => dependency == "vizia_core" || dependency.starts_with("accesskit"),
        Layer::App => true,
        // EDITOR-SPIKE.md prescribes `vizia` (baseview backend) and `vizia_baseview` for editors.
        Layer::Plugin => dependency == "vizia" || dependency == "vizia_baseview",
        _ => false,
    }
}

/// Checks every crate's path dependencies against the layer table.
pub fn check(workspace: &Workspace) -> Vec<Violation> {
    let layers: HashMap<&str, Option<Layer>> = workspace
        .crates
        .iter()
        .map(|c| (c.name.as_str(), Layer::of(&c.dir)))
        .collect();
    let mut violations = Vec::new();
    for krate in &workspace.crates {
        let Some(from_layer) = Layer::of(&krate.dir) else {
            violations.push(Violation::Unclassified {
                krate: krate.name.clone(),
                dir: krate.dir.clone(),
            });
            continue;
        };
        for dep in &krate.path_deps {
            match layers.get(dep.as_str()) {
                None => violations.push(Violation::UnknownPathDependency {
                    krate: krate.name.clone(),
                    dependency: dep.clone(),
                }),
                // The dependency itself is reported as unclassified.
                Some(None) => {}
                Some(Some(to_layer)) if !from_layer.may_depend_on(*to_layer) => {
                    violations.push(Violation::ForbiddenEdge {
                        from: krate.name.clone(),
                        from_layer,
                        to: dep.clone(),
                        to_layer: *to_layer,
                    });
                }
                Some(Some(_)) => {}
            }
        }
        if knows_no_plugin_format(from_layer) {
            for dep in &krate.dependencies {
                if is_plugin_format_crate(dep) {
                    violations.push(Violation::ForbiddenExternal {
                        krate: krate.name.clone(),
                        layer: from_layer,
                        dependency: dep.clone(),
                    });
                }
            }
        }
        for dep in &krate.dependencies {
            if is_ui_toolkit_crate(dep) && !ui_toolkit_allowed(from_layer, dep) {
                violations.push(if from_layer == Layer::UiKit && dep == "vizia" {
                    Violation::UiKitUsesUmbrella {
                        krate: krate.name.clone(),
                    }
                } else {
                    Violation::UiToolkitOutsideUi {
                        krate: krate.name.clone(),
                        layer: from_layer,
                        dependency: dep.clone(),
                    }
                });
            }
        }
    }
    violations
}

/// Runs `cargo metadata` for the current workspace and parses it.
pub fn load_workspace() -> Result<Workspace, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|e| format!("cannot run cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    parse_metadata(&output.stdout)
}

/// Parses `cargo metadata --format-version 1 --no-deps` output.
pub fn parse_metadata(json: &[u8]) -> Result<Workspace, String> {
    let value: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| format!("invalid cargo metadata: {e}"))?;
    let root = PathBuf::from(
        value["workspace_root"]
            .as_str()
            .ok_or("missing workspace_root")?,
    );
    let packages = value["packages"].as_array().ok_or("missing packages")?;
    let mut crates = Vec::with_capacity(packages.len());
    for package in packages {
        let name = package["name"]
            .as_str()
            .ok_or("package without name")?
            .to_owned();
        let manifest = PathBuf::from(
            package["manifest_path"]
                .as_str()
                .ok_or("package without manifest_path")?,
        );
        let dir = manifest
            .parent()
            .and_then(|d| d.strip_prefix(&root).ok())
            .map(Path::to_path_buf)
            .ok_or_else(|| format!("{name}: manifest outside the workspace root"))?;
        let path_deps = package["dependencies"]
            .as_array()
            .map(|deps| {
                deps.iter()
                    .filter(|d| d.get("path").is_some())
                    .filter_map(|d| d["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let dependencies = package["dependencies"]
            .as_array()
            .map(|deps| {
                deps.iter()
                    .filter_map(|d| d["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        crates.push(Crate {
            name,
            dir,
            path_deps,
            dependencies,
        });
    }
    Ok(Workspace { crates })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn krate(name: &str, dir: &str, deps: &[&str]) -> Crate {
        Crate {
            name: name.to_owned(),
            dir: PathBuf::from(dir),
            path_deps: deps.iter().map(|d| (*d).to_owned()).collect(),
            dependencies: deps.iter().map(|d| (*d).to_owned()).collect(),
        }
    }

    /// A crate with extra, non-path dependencies (crates.io names).
    fn krate_using(name: &str, dir: &str, external: &[&str]) -> Crate {
        Crate {
            dependencies: external.iter().map(|d| (*d).to_owned()).collect(),
            ..krate(name, dir, &[])
        }
    }

    /// Review finding M12: the layers below the adapters know no plugin format.
    #[test]
    fn plugin_format_crates_are_forbidden_below_the_adapters() {
        for (dir, layer) in [
            ("crates/units", Layer::Units),
            ("crates/domain", Layer::Domain),
            ("crates/dsp", Layer::Dsp),
            ("crates/mir", Layer::Mir),
            ("crates/application", Layer::Application),
        ] {
            for dependency in [
                "clack-host",
                "clack-extensions",
                "nice-plug",
                "nice-plug-core",
            ] {
                let ws = Workspace {
                    crates: vec![krate_using("lower", dir, &["serde", dependency])],
                };
                assert_eq!(
                    check(&ws),
                    vec![Violation::ForbiddenExternal {
                        krate: "lower".to_owned(),
                        layer,
                        dependency: dependency.to_owned(),
                    }],
                    "{dir} depending on {dependency}"
                );
            }
        }
    }

    #[test]
    fn adapters_the_sdk_and_plugins_may_use_plugin_format_crates() {
        let ws = Workspace {
            crates: vec![
                krate_using(
                    "engine",
                    "crates/adapters/engine",
                    &["clack-host", "clack-extensions"],
                ),
                krate_using("sdk", "crates/plugin-sdk", &["nice-plug"]),
                krate_using("plugin", "plugins/compressor", &["nice-plug"]),
            ],
        };
        assert_eq!(check(&ws), vec![]);
    }

    #[test]
    fn units_is_the_bottom_layer() {
        assert_eq!(Layer::of(Path::new("crates/units")), Some(Layer::Units));
        assert!(Layer::Domain.may_depend_on(Layer::Units));
        assert!(Layer::Dsp.may_depend_on(Layer::Units));
        assert!(Layer::Adapter.may_depend_on(Layer::Units));
        assert!(!Layer::Units.may_depend_on(Layer::Dsp));
        assert!(!Layer::Domain.may_depend_on(Layer::Dsp));
        assert!(!Layer::Dsp.may_depend_on(Layer::Domain));
    }

    #[test]
    fn classifies_crates_by_directory() {
        assert_eq!(Layer::of(Path::new("crates/domain")), Some(Layer::Domain));
        assert_eq!(
            Layer::of(Path::new("crates/adapters/logging")),
            Some(Layer::Adapter)
        );
        assert_eq!(Layer::of(Path::new("apps/cli")), Some(Layer::App));
        assert_eq!(
            Layer::of(Path::new("plugins/compressor")),
            Some(Layer::Plugin)
        );
        assert_eq!(Layer::of(Path::new("xtask")), Some(Layer::Tool));
        assert_eq!(Layer::of(Path::new("misc/thing")), None);
    }

    #[test]
    fn allowed_edges_produce_no_violations() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-domain", "crates/domain", &[]),
                krate("infamous-dsp", "crates/dsp", &[]),
                krate("infamous-mir", "crates/mir", &["infamous-dsp"]),
                krate(
                    "infamous-application",
                    "crates/application",
                    &["infamous-domain", "infamous-mir"],
                ),
                krate(
                    "infamous-adapter-logging",
                    "crates/adapters/logging",
                    &["infamous-application"],
                ),
                krate(
                    "infamous-cli",
                    "apps/cli",
                    &["infamous-application", "infamous-adapter-logging"],
                ),
            ],
        };
        assert_eq!(check(&ws), vec![]);
    }

    #[test]
    fn inner_layer_depending_outward_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate(
                    "infamous-domain",
                    "crates/domain",
                    &["infamous-application"],
                ),
                krate("infamous-application", "crates/application", &[]),
            ],
        };
        assert_eq!(
            check(&ws),
            vec![Violation::ForbiddenEdge {
                from: "infamous-domain".to_owned(),
                from_layer: Layer::Domain,
                to: "infamous-application".to_owned(),
                to_layer: Layer::Application,
            }]
        );
    }

    #[test]
    fn adapter_depending_on_adapter_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate(
                    "infamous-adapter-a",
                    "crates/adapters/a",
                    &["infamous-adapter-b"],
                ),
                krate("infamous-adapter-b", "crates/adapters/b", &[]),
            ],
        };
        assert_eq!(check(&ws).len(), 1);
    }

    #[test]
    fn plugin_depending_on_application_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-plugin-x", "plugins/x", &["infamous-application"]),
                krate("infamous-application", "crates/application", &[]),
            ],
        };
        assert_eq!(check(&ws).len(), 1);
    }

    #[test]
    fn plugin_sdk_sits_between_dsp_and_the_plugins() {
        assert_eq!(
            Layer::of(Path::new("crates/plugin-sdk")),
            Some(Layer::PluginSdk)
        );
        assert!(Layer::PluginSdk.may_depend_on(Layer::Units));
        assert!(Layer::PluginSdk.may_depend_on(Layer::Dsp));
        assert!(!Layer::PluginSdk.may_depend_on(Layer::Domain));
        assert!(!Layer::PluginSdk.may_depend_on(Layer::Application));
        assert!(!Layer::PluginSdk.may_depend_on(Layer::Adapter));
        assert!(Layer::Plugin.may_depend_on(Layer::PluginSdk));
        assert!(Layer::App.may_depend_on(Layer::PluginSdk));
        // Nothing else may reach into the SDK: the host talks to plugins only through CLAP.
        assert!(!Layer::Adapter.may_depend_on(Layer::PluginSdk));
        assert!(!Layer::Application.may_depend_on(Layer::PluginSdk));
        assert!(!Layer::Dsp.may_depend_on(Layer::PluginSdk));
    }

    #[test]
    fn a_plugin_may_use_the_sdk_but_not_the_domain() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-dsp", "crates/dsp", &[]),
                krate(
                    "infamous-plugin-sdk",
                    "crates/plugin-sdk",
                    &["infamous-dsp"],
                ),
                krate(
                    "infamous-plugin-compressor",
                    "plugins/compressor",
                    &["infamous-dsp", "infamous-plugin-sdk"],
                ),
                krate("infamous-domain", "crates/domain", &[]),
                krate("infamous-plugin-bad", "plugins/bad", &["infamous-domain"]),
            ],
        };
        let violations = check(&ws);
        assert_eq!(violations.len(), 1);
        assert!(matches!(
            &violations[0],
            Violation::ForbiddenEdge { from, to, .. }
                if from == "infamous-plugin-bad" && to == "infamous-domain"
        ));
    }

    #[test]
    fn an_adapter_depending_on_the_sdk_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-plugin-sdk", "crates/plugin-sdk", &[]),
                krate(
                    "infamous-adapter-engine",
                    "crates/adapters/engine",
                    &["infamous-plugin-sdk"],
                ),
            ],
        };
        assert_eq!(check(&ws).len(), 1);
    }

    #[test]
    fn unclassified_crate_is_a_violation() {
        let ws = Workspace {
            crates: vec![krate("stray", "misc/stray", &[])],
        };
        assert_eq!(
            check(&ws),
            vec![Violation::Unclassified {
                krate: "stray".to_owned(),
                dir: PathBuf::from("misc/stray")
            }]
        );
    }

    #[test]
    fn path_dependency_outside_the_workspace_is_a_violation() {
        let ws = Workspace {
            crates: vec![krate("infamous-dsp", "crates/dsp", &["audiofx"])],
        };
        assert_eq!(
            check(&ws),
            vec![Violation::UnknownPathDependency {
                krate: "infamous-dsp".to_owned(),
                dependency: "audiofx".to_owned()
            }]
        );
    }

    #[test]
    fn parses_cargo_metadata_keeping_only_path_dependencies() {
        let json = br#"{
            "workspace_root": "/repo",
            "packages": [{
                "name": "infamous-mir",
                "manifest_path": "/repo/crates/mir/Cargo.toml",
                "dependencies": [
                    {"name": "infamous-dsp", "path": "/repo/crates/dsp", "kind": null},
                    {"name": "serde_json", "kind": null}
                ]
            }]
        }"#;
        let ws = parse_metadata(json).unwrap();
        assert_eq!(ws.crates.len(), 1);
        assert_eq!(ws.crates[0].dir, PathBuf::from("crates/mir"));
        assert_eq!(ws.crates[0].path_deps, vec!["infamous-dsp".to_owned()]);
        assert_eq!(
            ws.crates[0].dependencies,
            vec!["infamous-dsp".to_owned(), "serde_json".to_owned()]
        );
    }

    #[test]
    fn ui_kit_and_the_gallery_are_classified() {
        assert_eq!(Layer::of(Path::new("crates/ui-kit")), Some(Layer::UiKit));
        assert_eq!(Layer::of(Path::new("apps/gallery")), Some(Layer::App));
    }

    #[test]
    fn ui_kit_depends_on_nothing_of_ours() {
        for target in Layer::ALL.iter().filter(|&&l| l != Layer::UiKit) {
            assert!(
                !Layer::UiKit.may_depend_on(*target),
                "ui-kit must not depend on {target:?}"
            );
        }
    }

    #[test]
    fn only_plugins_and_apps_may_use_ui_kit() {
        assert!(Layer::Plugin.may_depend_on(Layer::UiKit));
        assert!(Layer::App.may_depend_on(Layer::UiKit));
        for layer in Layer::ALL
            .iter()
            .filter(|&&l| l != Layer::Plugin && l != Layer::App)
        {
            assert!(
                !layer.may_depend_on(Layer::UiKit),
                "{layer:?} must not depend on ui-kit"
            );
        }
    }

    #[test]
    fn a_ui_kit_crate_that_depends_on_a_workspace_crate_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-units", "crates/units", &[]),
                krate("infamous-ui-kit", "crates/ui-kit", &["infamous-units"]),
                krate(
                    "infamous-adapter-engine",
                    "crates/adapters/engine",
                    &["infamous-ui-kit"],
                ),
            ],
        };
        let violations = check(&ws);
        assert_eq!(violations.len(), 2);
        assert!(violations.iter().any(|v| matches!(
            v,
            Violation::ForbiddenEdge { from, to, .. }
                if from == "infamous-ui-kit" && to == "infamous-units"
        )));
        assert!(violations.iter().any(|v| matches!(
            v,
            Violation::ForbiddenEdge { from, to, .. }
                if from == "infamous-adapter-engine" && to == "infamous-ui-kit"
        )));
    }

    #[test]
    fn layer_all_lists_every_variant() {
        for layer in Layer::ALL {
            match layer {
                Layer::Units
                | Layer::Domain
                | Layer::Dsp
                | Layer::Mir
                | Layer::Application
                | Layer::Adapter
                | Layer::App
                | Layer::Plugin
                | Layer::PluginSdk
                | Layer::UiKit
                | Layer::Tool => {}
            }
        }
        assert_eq!(Layer::ALL.len(), 11);
    }

    #[test]
    fn skia_and_winit_are_ui_toolkit_crates() {
        assert!(is_ui_toolkit_crate("vizia_core"));
        assert!(is_ui_toolkit_crate("vizia_baseview"));
        assert!(is_ui_toolkit_crate("vizia"));
        assert!(is_ui_toolkit_crate("skia-safe"));
        assert!(is_ui_toolkit_crate("skia-bindings"));
        assert!(is_ui_toolkit_crate("winit"));
        assert!(is_ui_toolkit_crate("accesskit"));
        assert!(is_ui_toolkit_crate("baseview"));
        assert!(!is_ui_toolkit_crate("serde"));
        assert!(!is_ui_toolkit_crate("clack-host"));
    }

    #[test]
    fn a_vizia_dependency_in_the_domain_is_a_violation() {
        let ws = Workspace {
            crates: vec![krate_using("infamous-domain", "crates/domain", &["vizia"])],
        };
        assert_eq!(
            check(&ws),
            vec![Violation::UiToolkitOutsideUi {
                krate: "infamous-domain".to_owned(),
                layer: Layer::Domain,
                dependency: "vizia".to_owned(),
            }]
        );
    }

    #[test]
    fn ui_kit_may_use_vizia_core() {
        let ws = Workspace {
            crates: vec![krate_using(
                "infamous-ui-kit",
                "crates/ui-kit",
                &["vizia_core"],
            )],
        };
        assert_eq!(check(&ws), vec![]);
    }

    #[test]
    fn ui_kit_may_use_accesskit_for_screen_reader_actions() {
        let ws = Workspace {
            crates: vec![krate_using(
                "infamous-ui-kit",
                "crates/ui-kit",
                &["vizia_core", "accesskit"],
            )],
        };
        assert_eq!(check(&ws), vec![]);
    }

    #[test]
    fn the_domain_may_not_use_accesskit() {
        let ws = Workspace {
            crates: vec![krate_using(
                "infamous-domain",
                "crates/domain",
                &["accesskit"],
            )],
        };
        assert_eq!(
            check(&ws),
            vec![Violation::UiToolkitOutsideUi {
                krate: "infamous-domain".to_owned(),
                layer: Layer::Domain,
                dependency: "accesskit".to_owned(),
            }]
        );
    }

    #[test]
    fn ui_kit_using_the_vizia_umbrella_is_a_violation() {
        let ws = Workspace {
            crates: vec![krate_using("infamous-ui-kit", "crates/ui-kit", &["vizia"])],
        };
        assert_eq!(
            check(&ws),
            vec![Violation::UiKitUsesUmbrella {
                krate: "infamous-ui-kit".to_owned(),
            }]
        );
    }

    #[test]
    fn apps_may_use_vizia() {
        let ws = Workspace {
            crates: vec![krate_using("infamous-gallery", "apps/gallery", &["vizia"])],
        };
        assert_eq!(check(&ws), vec![]);
    }

    #[test]
    fn a_plugin_crate_follows_the_spike() {
        // Positive: the editor route verified by EDITOR-SPIKE.md.
        let allowed = Workspace {
            crates: vec![krate_using(
                "plugin",
                "plugins/x",
                &["vizia", "vizia_baseview"],
            )],
        };
        assert_eq!(check(&allowed), vec![]);

        // Negative: a different UI-toolkit crate is still forbidden.
        let forbidden = Workspace {
            crates: vec![krate_using("plugin", "plugins/x", &["vizia_winit"])],
        };
        assert_eq!(
            check(&forbidden),
            vec![Violation::UiToolkitOutsideUi {
                krate: "plugin".to_owned(),
                layer: Layer::Plugin,
                dependency: "vizia_winit".to_owned(),
            }]
        );
    }
}
