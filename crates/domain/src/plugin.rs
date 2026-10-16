//! Identity of plugins and the saved state of an effect.

use std::sync::Arc;

use crate::stem::EffectKind;

/// Prefix of an [`EffectKind`] that names a CLAP plugin: `clap:<plugin id>`.
const CLAP_KIND_PREFIX: &str = "clap:";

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
