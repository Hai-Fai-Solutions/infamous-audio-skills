//! Maps effect kinds to constructors.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use infamous_domain::{EffectSlot, GraphError, StemId};
use infamous_dsp::{AudioEffect, GainEffect, LowPass};
use infamous_units::{Db, Hz, SampleRate};

use crate::effect_control::EffectControl;

/// Builds an effect from its slot parameters.
pub type EffectBuilder = Box<
    dyn Fn(&BTreeMap<String, f32>, SampleRate) -> Result<Box<dyn AudioEffect>, String>
        + Send
        + Sync,
>;

/// What a resolver is asked to build.
pub struct CreateRequest<'a> {
    /// The slot, including its saved state.
    pub slot: &'a EffectSlot,
    /// Project sample rate.
    pub rate: SampleRate,
    /// Channels of the signal at this point of the chain (1 or 2). A resolver builds the effect
    /// for exactly this layout when the plugin allows it.
    pub channels: usize,
}

/// A freshly built effect and, for plugins, its main-thread control.
pub struct CreatedEffect {
    /// Runs on the audio thread.
    pub effect: Box<dyn AudioEffect>,
    /// Stays on the main thread.
    pub control: Option<Box<dyn EffectControl>>,
}

/// Builds the effects of one family of kinds (for example every `clap:` kind).
pub trait EffectResolver: Send + Sync {
    /// Builds the effect for `request`, or says why not.
    fn create(&self, request: &CreateRequest<'_>) -> Result<CreatedEffect, String>;
}

/// Why a graph could not be turned into a runnable schedule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompileError {
    /// No builder registered for this effect kind.
    #[error("unknown effect kind {0:?}")]
    UnknownEffect(String),
    /// A builder rejected its parameters.
    #[error("effect {kind:?} could not be created: {message}")]
    EffectFailed {
        /// Effect kind.
        kind: String,
        /// Builder message.
        message: String,
    },
    /// A source could not be opened or does not match the stem.
    #[error("stem {stem:?}: {message}")]
    Source {
        /// The stem.
        stem: StemId,
        /// What is wrong.
        message: String,
    },
    /// The graph itself is invalid.
    #[error("invalid graph")]
    Invalid(#[from] GraphError),
}

/// The effects the engine can instantiate.
#[derive(Default)]
pub struct EffectRegistry {
    builders: HashMap<String, EffectBuilder>,
    resolvers: Vec<(String, Arc<dyn EffectResolver>)>,
}

impl EffectRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry with the built-in `gain` (`db`) and `lowpass` (`hz`, `q`) effects.
    pub fn with_builtin() -> Self {
        let mut registry = Self::new();
        registry.register(
            "gain",
            Box::new(|params, _| {
                let db = params.get("db").copied().unwrap_or(0.0);
                let gain = Db(db).to_linear();
                if !gain.is_finite() {
                    return Err("gain db out of range".to_owned());
                }
                Ok(Box::new(GainEffect::new(Db(db))) as Box<dyn AudioEffect>)
            }),
        );
        registry.register(
            "lowpass",
            Box::new(|params, rate| {
                let hz = params.get("hz").copied().unwrap_or(1_000.0);
                let q = params.get("q").copied().unwrap_or(0.707);
                if !(hz > 0.0 && hz < rate.0 as f32 / 2.0 && q >= 1e-6) {
                    return Err("cutoff or q out of range".to_owned());
                }
                Ok(Box::new(LowPass::new(Hz(hz), q, rate)) as Box<dyn AudioEffect>)
            }),
        );
        registry
    }

    /// Registers (or replaces) a builder.
    pub fn register(&mut self, kind: impl Into<String>, builder: EffectBuilder) {
        self.builders.insert(kind.into(), builder);
    }

    /// Hands every kind that starts with `prefix` (for example `clap:`) to `resolver`. Kinds with
    /// a registered builder keep using the builder.
    pub fn register_resolver(
        &mut self,
        prefix: impl Into<String>,
        resolver: Arc<dyn EffectResolver>,
    ) {
        self.resolvers.push((prefix.into(), resolver));
    }

    pub(crate) fn create(
        &self,
        slot: &EffectSlot,
        rate: SampleRate,
        channels: usize,
    ) -> Result<CreatedEffect, CompileError> {
        let failed = |message: String| CompileError::EffectFailed {
            kind: slot.kind.0.clone(),
            message,
        };
        if let Some(builder) = self.builders.get(&slot.kind.0) {
            return builder(&slot.params, rate)
                .map(|effect| CreatedEffect {
                    effect,
                    control: None,
                })
                .map_err(failed);
        }
        if let Some((_, resolver)) = self
            .resolvers
            .iter()
            .find(|(prefix, _)| slot.kind.0.starts_with(prefix.as_str()))
        {
            return resolver
                .create(&CreateRequest {
                    slot,
                    rate,
                    channels,
                })
                .map_err(failed);
        }
        Err(CompileError::UnknownEffect(slot.kind.0.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_domain::{EffectKind, SlotId};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    struct StubResolver {
        fail: bool,
    }

    impl EffectResolver for StubResolver {
        fn create(&self, request: &CreateRequest<'_>) -> Result<CreatedEffect, String> {
            if self.fail {
                return Err("plugin missing".to_owned());
            }
            assert_eq!(request.channels, 2);
            Ok(CreatedEffect {
                effect: Box::new(GainEffect::new(Db(-6.0))),
                control: None,
            })
        }
    }

    #[test]
    fn kinds_with_a_registered_prefix_go_to_the_resolver() {
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver("clap:", Arc::new(StubResolver { fail: false }));
        let created = registry
            .create(&slot("clap:com.example.x", &[]), SampleRate(48_000), 2)
            .unwrap();
        assert!(created.control.is_none());
    }

    #[test]
    fn built_in_builders_win_over_resolvers_and_unknown_kinds_still_fail() {
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver("", Arc::new(StubResolver { fail: true }));
        // `gain` has a builder, so the failing catch-all resolver is never asked.
        assert!(
            registry
                .create(&slot("gain", &[]), SampleRate(48_000), 2)
                .is_ok()
        );
        let plain = EffectRegistry::with_builtin();
        assert!(matches!(
            plain.create(&slot("clap:x", &[]), SampleRate(48_000), 2),
            Err(CompileError::UnknownEffect(kind)) if kind == "clap:x"
        ));
    }

    #[test]
    fn a_resolver_failure_names_the_kind() {
        let mut registry = EffectRegistry::new();
        registry.register_resolver("clap:", Arc::new(StubResolver { fail: true }));
        assert!(matches!(
            registry.create(&slot("clap:x", &[]), SampleRate(48_000), 2),
            Err(CompileError::EffectFailed { kind, message })
                if kind == "clap:x" && message == "plugin missing"
        ));
    }

    fn slot(kind: &str, params: &[(&str, f32)]) -> EffectSlot {
        EffectSlot {
            id: SlotId(1),
            kind: EffectKind(kind.into()),
            bypassed: false,
            state: None,
            params: params
                .iter()
                .map(|(k, v)| ((*k).to_owned(), *v))
                .collect::<BTreeMap<String, f32>>(),
        }
    }

    #[test]
    fn non_finite_parameters_are_rejected() {
        let registry = EffectRegistry::with_builtin();
        let rate = SampleRate(48_000);
        assert!(matches!(
            registry.create(&slot("gain", &[("db", f32::NAN)]), rate, 1),
            Err(CompileError::EffectFailed { kind, .. }) if kind == "gain"
        ));
        assert!(matches!(
            registry.create(&slot("lowpass", &[("hz", f32::NAN), ("q", 0.7)]), rate, 1),
            Err(CompileError::EffectFailed { kind, .. }) if kind == "lowpass"
        ));
    }

    #[test]
    fn overflowing_parameters_are_rejected() {
        let registry = EffectRegistry::with_builtin();
        let rate = SampleRate(48_000);
        assert!(matches!(
            registry.create(&slot("gain", &[("db", 800.0)]), rate, 1),
            Err(CompileError::EffectFailed { kind, .. }) if kind == "gain"
        ));
        assert!(matches!(
            registry.create(&slot("lowpass", &[("hz", 1_000.0), ("q", 1e-41)]), rate, 1),
            Err(CompileError::EffectFailed { kind, .. }) if kind == "lowpass"
        ));
    }
}
