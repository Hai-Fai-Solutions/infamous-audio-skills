//! The stand-in for a plugin that cannot be loaded.
//!
//! A project must open even when a plugin was uninstalled, disabled or fails to start. The slot
//! then runs a pass-through and keeps the state it was given, so nothing the user set up is lost
//! and the plugin picks it up again once it is available.

use infamous_application::EffectParam;
use infamous_domain::{EffectState, PluginId};
use infamous_dsp::{AudioEffect, ChannelSupport};

use crate::effect_control::{ControlError, ControlEvent, EffectControl};

/// Passes audio through unchanged.
pub(super) struct PassThrough;

impl AudioEffect for PassThrough {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {}

    fn process(&mut self, _channels: &mut [&mut [f32]]) {}
}

/// Control of a missing plugin: no parameters, and the saved state it was created with.
pub(super) struct PlaceholderControl {
    plugin: PluginId,
    reason: String,
    state: Option<EffectState>,
}

impl PlaceholderControl {
    pub fn new(plugin: PluginId, reason: String, state: Option<EffectState>) -> Self {
        Self {
            plugin,
            reason,
            state,
        }
    }
}

impl EffectControl for PlaceholderControl {
    fn available(&self) -> bool {
        false
    }

    fn name(&self) -> String {
        format!("{} (unavailable: {})", self.plugin.0, self.reason)
    }

    fn latency(&self) -> u32 {
        0
    }

    fn params(&mut self) -> Vec<EffectParam> {
        Vec::new()
    }

    fn check_param(&mut self, _id: u32, _value: f64) -> Result<(), ControlError> {
        Err(ControlError(format!(
            "{} is unavailable: {}",
            self.plugin.0, self.reason
        )))
    }

    fn set_param(&mut self, _id: u32, _value: f64) -> Result<EffectParam, ControlError> {
        Err(ControlError(format!(
            "{} is unavailable: {}",
            self.plugin.0, self.reason
        )))
    }

    fn save_state(&mut self) -> Result<Vec<u8>, ControlError> {
        self.state
            .as_ref()
            .map(|state| state.as_bytes().to_vec())
            .ok_or_else(|| ControlError(format!("{} has no saved state", self.plugin.0)))
    }

    fn poll(&mut self) -> Vec<ControlEvent> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_placeholder_passes_audio_through_unchanged() {
        let mut effect = PassThrough;
        let mut block = vec![0.1, -0.2, 0.3];
        effect.process(&mut [&mut block]);
        assert_eq!(block, vec![0.1, -0.2, 0.3]);
        assert_eq!(effect.latency(), 0);
    }

    #[test]
    fn the_placeholder_keeps_its_state_and_refuses_edits() {
        let mut control = PlaceholderControl::new(
            PluginId("com.example.gone".into()),
            "not installed".into(),
            Some(EffectState::new(vec![1, 2, 3])),
        );
        assert!(!control.available());
        assert!(control.name().contains("not installed"));
        assert_eq!(control.save_state().unwrap(), vec![1, 2, 3]);
        assert!(control.set_param(1, 0.5).is_err());
        assert!(control.params().is_empty());
        let mut stateless = PlaceholderControl::new(PluginId("x".into()), "y".into(), None);
        assert!(stateless.save_state().is_err());
    }
}
