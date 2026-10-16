//! Creating hosted plugin effects for the engine's effect registry.

use std::ffi::CString;
use std::path::Path;
use std::sync::Arc;

use clack_extensions::latency::PluginLatency;
use clack_extensions::state::PluginState;
use clack_host::prelude::*;
use infamous_application::PluginLocator;
use infamous_domain::PluginId;

use super::control::ClapControl;
use super::effect::ClapEffect;
use super::entry::load_entry;
use super::host::{Flags, Host, HostMain, HostShared};
use super::layout;
use super::placeholder::{PassThrough, PlaceholderControl};
use super::{CHANGE_QUEUE, MAX_FRAMES};
use crate::registry::{CreateRequest, CreatedEffect, EffectResolver};

/// Resolves `clap:<plugin id>` kinds: finds the file through the catalog and starts the plugin.
pub struct ClapEffectResolver {
    locator: Arc<dyn PluginLocator>,
}

impl ClapEffectResolver {
    /// A resolver that finds plugin files through `locator`.
    pub fn new(locator: Arc<dyn PluginLocator>) -> Self {
        Self { locator }
    }
}

fn host_info() -> Result<HostInfo, String> {
    HostInfo::new(
        "infamous-audio",
        "Hai-Fai Solutions",
        "https://github.com/Hai-Fai-Solutions/infamous-audio-skills",
        env!("CARGO_PKG_VERSION"),
    )
    .map_err(|e| format!("invalid host information: {e}"))
}

/// Starts the plugin `id` from the bundle at `path` for the chain position in `request`.
fn start(path: &Path, id: &PluginId, request: &CreateRequest<'_>) -> Result<CreatedEffect, String> {
    let entry = load_entry(path).map_err(|e| e.to_string())?;
    let clap_id = CString::new(id.0.as_str()).map_err(|_| "the plugin id contains a NUL")?;
    let flags = Arc::new(Flags::default());
    let shared_flags = Arc::clone(&flags);
    let mut instance = PluginInstance::<Host>::new(
        move |_| HostShared {
            flags: shared_flags,
        },
        |shared| HostMain::new(shared),
        &entry,
        &clap_id,
        &host_info()?,
    )
    .map_err(|e| format!("cannot create the plugin: {e}"))?;

    let chosen = layout::choose(&mut instance, request.channels)?;
    if let Some(bytes) = request.slot.state.as_ref().map(|s| s.as_bytes()) {
        let state: Option<PluginState> = instance.plugin_handle().get_extension();
        if let Some(state) = state {
            state
                .load(&instance.plugin_handle(), &mut &bytes[..])
                .map_err(|e| format!("the saved plugin state could not be loaded: {e}"))?;
        }
    }
    let configuration = PluginAudioConfiguration {
        sample_rate: f64::from(request.rate.0),
        min_frames_count: 1,
        max_frames_count: MAX_FRAMES as u32,
    };
    let processor = instance
        .activate(|_, _| (), configuration)
        .map_err(|e| format!("cannot activate the plugin: {e}"))?;
    let latency = {
        let ext: Option<PluginLatency> = instance.plugin_handle().get_extension();
        ext.map_or(0, |ext| ext.get(&instance.plugin_handle()))
    };

    let name = entry
        .get_plugin_factory()
        .and_then(|factory| {
            factory
                .plugin_descriptors()
                .find(|d| d.id().is_some_and(|i| i == clap_id.as_c_str()))
                .and_then(|d| d.name().map(|n| n.to_string_lossy().into_owned()))
        })
        .unwrap_or_else(|| id.0.clone());

    let alive = Arc::new(());
    let (producer, consumer) = rtrb::RingBuffer::new(CHANGE_QUEUE);
    let effect = ClapEffect::new(
        processor,
        consumer,
        Arc::clone(&flags),
        chosen.support(request.channels),
        chosen.channels,
        latency,
        Arc::clone(&alive),
    );
    let control = ClapControl::new(
        instance,
        flags,
        producer,
        name,
        latency,
        Arc::downgrade(&alive),
    );
    Ok(CreatedEffect {
        effect: Box::new(effect),
        control: Some(Box::new(control)),
    })
}

/// A pass-through that keeps the slot's saved state, for a plugin that cannot run.
fn placeholder(id: PluginId, reason: String, request: &CreateRequest<'_>) -> CreatedEffect {
    tracing::warn!(plugin = %id.0, %reason, "plugin unavailable, the slot passes audio through");
    CreatedEffect {
        effect: Box::new(PassThrough),
        control: Some(Box::new(PlaceholderControl::new(
            id,
            reason,
            request.slot.state.clone(),
        ))),
    }
}

impl EffectResolver for ClapEffectResolver {
    fn create(&self, request: &CreateRequest<'_>) -> Result<CreatedEffect, String> {
        let id = request
            .slot
            .kind
            .plugin_id()
            .ok_or_else(|| format!("{:?} is not a plugin kind", request.slot.kind.0))?;
        let started = self
            .locator
            .locate(&id)
            .map_err(|e| e.to_string())
            .and_then(|location| start(&location.path, &id, request));
        Ok(started.unwrap_or_else(|reason| placeholder(id, reason, request)))
    }
}
