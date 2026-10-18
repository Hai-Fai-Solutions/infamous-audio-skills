//! Identity of plugins and the saved state of an effect.
//!
//! An [`EffectKind`] is a string saved verbatim in every project. Built-in effects use plain
//! names (`gain`, `lowpass`); a plugin effect is `clap:<plugin id>`. The prefix is therefore part of
//! the stored project format — this module owns it so that the writers and readers of the format
//! (the engine's resolver registration, the project storage, the tests) share one literal. The domain
//! does not know how to host a plugin; it only knows how a plugin slot is spelled.

use std::sync::Arc;

use crate::stem::EffectKind;

/// Prefix of an [`EffectKind`] that names a CLAP plugin: `clap:<plugin id>`. Frozen: changing it
/// orphans every plugin slot in every saved project.
pub const CLAP_KIND_PREFIX: &str = "clap:";

/// The CLAP id of a plugin, for example `com.hai-fai.infamous.compressor`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PluginId(pub String);

/// The saved state of one effect: the opaque bytes its plugin wrote.
///
/// Cloning is cheap (shared bytes), so graphs that carry states stay cheap to copy and compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectState(Arc<[u8]>);

impl EffectState {
    /// A state made of `bytes`.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes.into())
    }

    /// The saved bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl EffectKind {
    /// The kind of an effect that is the CLAP plugin `id`.
    pub fn clap(id: &PluginId) -> Self {
        Self(format!("{CLAP_KIND_PREFIX}{}", id.0))
    }

    /// The plugin this kind names, if it names one (built-in kinds return `None`).
    pub fn plugin_id(&self) -> Option<PluginId> {
        self.0
            .strip_prefix(CLAP_KIND_PREFIX)
            .filter(|id| !id.is_empty())
            .map(|id| PluginId(id.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clap_kind_round_trips_to_its_plugin_id() {
        let id = PluginId("com.hai-fai.infamous.compressor".into());
        let kind = EffectKind::clap(&id);
        assert_eq!(kind.0, "clap:com.hai-fai.infamous.compressor");
        assert_eq!(kind.plugin_id(), Some(id));
    }

    /// The prefix is part of the saved project format: every stored plugin slot has a kind that
    /// starts with it. Changing it would orphan them all, so this test is a tripwire, not a
    /// restatement.
    #[test]
    fn the_clap_kind_prefix_is_part_of_the_saved_project_format() {
        assert_eq!(
            CLAP_KIND_PREFIX, "clap:",
            "changing the prefix orphans every plugin slot in every saved project; write a migration first"
        );
        let kind = EffectKind::clap(&PluginId("com.example.a".into()));
        assert!(kind.0.starts_with(CLAP_KIND_PREFIX));
    }

    #[test]
    fn built_in_and_empty_kinds_name_no_plugin() {
        assert_eq!(EffectKind("gain".into()).plugin_id(), None);
        assert_eq!(EffectKind("clap:".into()).plugin_id(), None);
    }

    #[test]
    fn states_compare_by_content_and_clone_cheaply() {
        let a = EffectState::new(vec![1, 2, 3]);
        assert_eq!(a, EffectState::new(vec![1, 2, 3]));
        assert_ne!(a, EffectState::new(vec![1]));
        assert_eq!(a.clone().as_bytes(), &[1, 2, 3]);
    }
}
