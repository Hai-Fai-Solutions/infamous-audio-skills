//! Maps effect kinds to constructors.

use std::collections::{BTreeMap, HashMap};

use infamous_domain::{EffectSlot, GraphError, StemId};
use infamous_dsp::{AudioEffect, GainEffect, LowPass};
use infamous_units::{Db, Hz, SampleRate};

/// Builds an effect from its slot parameters.
pub type EffectBuilder = Box<
    dyn Fn(&BTreeMap<String, f32>, SampleRate) -> Result<Box<dyn AudioEffect>, String>
        + Send
        + Sync,
>;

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

    pub(crate) fn create(
        &self,
        slot: &EffectSlot,
        rate: SampleRate,
    ) -> Result<Box<dyn AudioEffect>, CompileError> {
        let builder = self
            .builders
            .get(&slot.kind.0)
            .ok_or_else(|| CompileError::UnknownEffect(slot.kind.0.clone()))?;
        builder(&slot.params, rate).map_err(|message| CompileError::EffectFailed {
            kind: slot.kind.0.clone(),
            message,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_domain::{EffectKind, SlotId};
    use std::collections::BTreeMap;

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
            registry.create(&slot("gain", &[("db", f32::NAN)]), rate),
            Err(CompileError::EffectFailed { kind, .. }) if kind == "gain"
        ));
        assert!(matches!(
            registry.create(&slot("lowpass", &[("hz", f32::NAN), ("q", 0.7)]), rate),
            Err(CompileError::EffectFailed { kind, .. }) if kind == "lowpass"
        ));
    }

    #[test]
    fn overflowing_parameters_are_rejected() {
        let registry = EffectRegistry::with_builtin();
        let rate = SampleRate(48_000);
        assert!(matches!(
            registry.create(&slot("gain", &[("db", 800.0)]), rate),
            Err(CompileError::EffectFailed { kind, .. }) if kind == "gain"
        ));
        assert!(matches!(
            registry.create(&slot("lowpass", &[("hz", 1_000.0), ("q", 1e-41)]), rate),
            Err(CompileError::EffectFailed { kind, .. }) if kind == "lowpass"
        ));
    }
}
