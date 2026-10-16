//! The main-thread half of a hosted plugin.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use clack_extensions::params::{ParamInfoBuffer, ParamInfoFlags, PluginParams};
use clack_extensions::state::PluginState;
use clack_host::prelude::*;
use infamous_application::EffectParam;
use rtrb::Producer;

use super::ParamChange;
use super::host::{Flags, Host};
use crate::effect_control::{ControlError, ControlEvent, EffectControl};

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Controls one plugin instance. Not `Send`: the instance belongs to its creating thread.
pub(super) struct ClapControl {
    instance: PluginInstance<Host>,
    flags: Arc<Flags>,
    changes: Producer<ParamChange>,
    name: String,
    latency: u32,
    params: Option<PluginParams>,
    state: Option<PluginState>,
    /// Values set through this control; the plugin applies them at the next block.
    pending: HashMap<u32, f64>,
    failures_seen: u64,
    alive: Weak<()>,
}

impl ClapControl {
    pub fn new(
        mut instance: PluginInstance<Host>,
        flags: Arc<Flags>,
        changes: Producer<ParamChange>,
        name: String,
        latency: u32,
        alive: Weak<()>,
    ) -> Self {
        let params = instance.plugin_handle().get_extension();
        let state = instance.plugin_handle().get_extension();
        Self {
            instance,
            flags,
            changes,
            name,
            latency,
            params,
            state,
            pending: HashMap::new(),
            failures_seen: 0,
            alive,
        }
    }

    fn describe(&mut self, index: u32) -> Option<EffectParam> {
        let params = self.params?;
        let mut buffer = ParamInfoBuffer::new();
        let info = params.get_info(&self.instance.plugin_handle(), index, &mut buffer)?;
        let (id, name, module) = (info.id, text(info.name), text(info.module));
        let (min, max, default) = (info.min_value, info.max_value, info.default_value);
        let stepped = info.flags.contains(ParamInfoFlags::IS_STEPPED);
        let value = match self.pending.get(&id.get()) {
            Some(value) => *value,
            None => params.get_value(&self.instance.plugin_handle(), id)?,
        };
        let mut scratch = [0_u8; 64];
        let shown = params
            .value_to_text(&self.instance.plugin_handle(), id, value, &mut scratch)
            .map(|bytes| text(bytes))
            .unwrap_or_else(|_| value.to_string());
        Some(EffectParam {
            id: id.get(),
            name,
            module,
            min,
            max,
            default,
            value,
            text: shown,
            stepped,
        })
    }

    fn find(&mut self, id: u32) -> Option<EffectParam> {
        let count = self.params?.count(&self.instance.plugin_handle());
        (0..count)
            .filter_map(|index| self.describe(index))
            .find(|p| p.id == id)
    }
}

impl EffectControl for ClapControl {
    fn available(&self) -> bool {
        true
    }

    fn name(&self) -> String {
        self.name.clone()
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn params(&mut self) -> Vec<EffectParam> {
        let Some(params) = self.params else {
            return Vec::new();
        };
        let count = params.count(&self.instance.plugin_handle());
        (0..count)
            .filter_map(|index| self.describe(index))
            .collect()
    }

    fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
        let known = self
            .find(id)
            .ok_or_else(|| ControlError(format!("the plugin has no parameter {id}")))?;
        if !value.is_finite() {
            return Err(ControlError(format!("{value} is not a valid value")));
        }
        let value = value.clamp(known.min, known.max);
        self.changes.push(ParamChange { id, value }).map_err(|_| {
            ControlError("too many parameter changes are waiting; try again".into())
        })?;
        self.pending.insert(id, value);
        self.find(id)
            .ok_or_else(|| ControlError(format!("the plugin lost parameter {id}")))
    }

    fn save_state(&mut self) -> Result<Vec<u8>, ControlError> {
        let state = self
            .state
            .ok_or_else(|| ControlError("the plugin cannot save its state".into()))?;
        let mut bytes = Vec::new();
        state
            .save(&self.instance.plugin_handle(), &mut bytes)
            .map_err(|e| ControlError(format!("saving the plugin state failed: {e}")))?;
        Ok(bytes)
    }

    fn in_use(&self) -> bool {
        self.alive.strong_count() > 0
    }

    fn poll(&mut self) -> Vec<ControlEvent> {
        if self.flags.callback.swap(false, Ordering::AcqRel) {
            self.instance.call_on_main_thread_callback();
        }
        let mut events = Vec::new();
        if self.flags.restart.swap(false, Ordering::AcqRel) {
            events.push(ControlEvent::RestartRequested);
        }
        if self.flags.state_dirty.swap(false, Ordering::AcqRel) {
            events.push(ControlEvent::StateChanged);
        }
        let failures = self.flags.failures.load(Ordering::Relaxed);
        if failures > self.failures_seen {
            events.push(ControlEvent::ProcessFailed {
                count: failures - self.failures_seen,
            });
            self.failures_seen = failures;
        }
        events
    }
}
