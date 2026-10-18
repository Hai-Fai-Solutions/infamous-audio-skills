//! Creating hosted plugin effects for the engine's effect registry.

use std::collections::{BTreeMap, HashMap};
use std::ffi::CString;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use clack_extensions::latency::PluginLatency;
use clack_extensions::state::PluginState;
use clack_host::prelude::*;
use infamous_application::{EffectParam, PluginLocator};
use infamous_domain::PluginId;

use super::control::ClapControl;
use super::effect::ClapEffect;
use super::entry::load_entry;
use super::host::{Flags, Host, HostMain, HostShared};
use super::layout;
use super::placeholder::{PassThrough, PlaceholderControl};
use super::{CHANGE_QUEUE, MAX_FRAMES};
use crate::effect_control::EffectControl;
use crate::registry::{CreateRequest, CreatedEffect, EffectResolver};

/// How long before the same plugin is warned about again.
const PLACEHOLDER_WARN_INTERVAL: Duration = Duration::from_secs(1);

/// Resolves `clap:<plugin id>` kinds: finds the file through the catalog and starts the plugin.
pub struct ClapEffectResolver {
    locator: Arc<dyn PluginLocator>,
    /// Last time each unavailable plugin was warned about, so a repeated compile stays quiet.
    warned: Mutex<HashMap<String, Instant>>,
}

impl ClapEffectResolver {
    /// A resolver that finds plugin files through `locator`.
    pub fn new(locator: Arc<dyn PluginLocator>) -> Self {
        Self {
            locator,
            warned: Mutex::new(HashMap::new()),
        }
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
    // Restoring saved state wins over the slot's parameter values below: state is the
    // fuller snapshot. A slot without restorable state — no state bytes, or a plugin that
    // does not export the `state` extension — falls back to its parameter values.
    let mut restored = false;
    if let Some(bytes) = request.slot.state.as_ref().map(|s| s.as_bytes()) {
        let state: Option<PluginState> = instance.plugin_handle().get_extension();
        if let Some(state) = state {
            state
                .load(&instance.plugin_handle(), &mut &bytes[..])
                .map_err(|e| format!("the saved plugin state could not be loaded: {e}"))?;
            restored = true;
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
    // Activation itself can raise `latency.changed()`: a plugin restored with a non-zero
    // latency re-announces it from `activate`. The host has just read that latency above, so
    // absorbing the announcement here is what keeps a restart-triggered rebuild from asking
    // for another rebuild on every poll. Anything the plugin announces afterwards — from
    // `process` or a callback — still reaches `ClapControl::poll` untouched.
    flags.restart.store(false, Ordering::Relaxed);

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
    let mut control = ClapControl::new(
        instance,
        flags,
        producer,
        name,
        latency,
        Arc::downgrade(&alive),
    );
    if !restored {
        apply_slot_params(&mut control, id, &request.slot.params);
    }
    Ok(CreatedEffect {
        effect: Box::new(effect),
        control: Some(Box::new(control)),
    })
}

/// Re-applies a slot's parameter values to a fresh instance.
///
/// This is the fallback for a slot whose state could not be carried over: a plugin that
/// does not export the CLAP `state` extension cannot be snapshotted, so the engine keeps
/// its current parameter values in the slot instead and this applies them at creation
/// (review finding M4). The keys are [`EffectParam::slot_key`] — group path plus display
/// name, never the display name alone, so two same-named parameters in different groups
/// bind to their own value (final review L-3). Values are skipped for parameters the
/// plugin no longer has, and a rejection is warned about — a silent revert to the
/// defaults is what this exists to prevent.
fn apply_slot_params(control: &mut ClapControl, id: &PluginId, params: &BTreeMap<String, f32>) {
    let available = control.params();
    for (key, wanted) in params {
        let Some(found) = find_slot_param(&available, key) else {
            tracing::debug!(
                plugin = %id.0,
                param = %key,
                "the plugin no longer has this parameter; the saved value is skipped"
            );
            continue;
        };
        if let Err(error) = control.set_param(found.id, f64::from(*wanted)) {
            tracing::warn!(
                plugin = %id.0,
                param = %key,
                %error,
                "the slot's saved parameter value could not be applied"
            );
        }
    }
}

/// The parameter `key` (see [`EffectParam::slot_key`]) names in `available`.
fn find_slot_param<'a>(available: &'a [EffectParam], key: &str) -> Option<&'a EffectParam> {
    available.iter().find(|param| param.slot_key() == key)
}

/// A pass-through that keeps the slot's saved state, for a plugin that cannot run.
///
/// The warning is rate-limited per plugin id: `ClapEffectResolver` is long-lived and holds the
/// state (there is no shared rate-limit helper in this crate; `NativeEngine::poll` follows the
/// same `last … : Instant` + one-second window convention for underruns and read errors).
fn placeholder(
    resolver: &ClapEffectResolver,
    id: PluginId,
    reason: String,
    request: &CreateRequest<'_>,
) -> CreatedEffect {
    let now = Instant::now();
    let due = {
        let mut warned = resolver
            .warned
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // The entry starts one interval in the past, so the very first sighting warns too.
        let last = warned
            .entry(id.0.clone())
            .or_insert(now - PLACEHOLDER_WARN_INTERVAL);
        let due = now.duration_since(*last) >= PLACEHOLDER_WARN_INTERVAL;
        if due {
            *last = now;
        }
        due
    };
    if due {
        tracing::warn!(plugin = %id.0, %reason, "plugin unavailable, the slot passes audio through");
    }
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
        Ok(started.unwrap_or_else(|reason| placeholder(self, id, reason, request)))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use infamous_application::{LocateError, PluginLocation, PluginLocator};
    use infamous_domain::{EffectKind, EffectSlot, PluginId, SlotId};
    use infamous_units::SampleRate;
    use tracing::span;
    use tracing::{Event, Level, Metadata, Subscriber};

    use super::*;

    /// A locator that knows no plugin at all, so every create ends at the placeholder.
    struct NothingInstalled;

    impl PluginLocator for NothingInstalled {
        fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
            Err(LocateError::NotInstalled(id.clone()))
        }
    }

    /// Counts the WARN-level events it sees; the counter is shared with the test so it can
    /// be read after `with_default` has consumed the subscriber.
    struct Warnings(Arc<AtomicUsize>);

    impl Subscriber for Warnings {
        fn enabled(&self, metadata: &Metadata<'_>) -> bool {
            *metadata.level() <= Level::WARN
        }
        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }
        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
        fn event(&self, _: &Event<'_>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn enter(&self, _: &span::Id) {}
        fn exit(&self, _: &span::Id) {}
    }

    /// A slot key selects the parameter in its own module: matching by display name alone
    /// would bind a saved value to whichever same-named parameter comes first (L-3).
    #[test]
    fn a_slot_key_selects_the_parameter_in_its_own_module() {
        let available = vec![
            listed(1, "Amp", "Amount"),
            listed(2, "Env", "Amount"),
            listed(3, "", "Amount"),
        ];
        assert_eq!(
            find_slot_param(&available, "Amp/Amount").map(|p| p.id),
            Some(1)
        );
        assert_eq!(
            find_slot_param(&available, "Env/Amount").map(|p| p.id),
            Some(2)
        );
        assert_eq!(find_slot_param(&available, "Amount").map(|p| p.id), Some(3));
        assert!(find_slot_param(&available, "Amp/Threshold").is_none());
    }

    /// One parameter as a plugin would report it.
    fn listed(id: u32, module: &str, name: &str) -> EffectParam {
        EffectParam {
            id,
            name: name.to_owned(),
            module: module.to_owned(),
            min: 0.0,
            max: 1.0,
            default: 0.0,
            value: 0.0,
            text: String::new(),
            stepped: false,
        }
    }

    /// A repeated compile for the same unavailable plugin must not warn again within the
    /// rate-limit window, and must warn again once the window has passed (P11).
    #[test]
    fn an_unavailable_plugin_is_warned_about_at_most_once_a_second() {
        let resolver = ClapEffectResolver::new(Arc::new(NothingInstalled));
        let slot = EffectSlot {
            id: SlotId(1),
            kind: EffectKind::clap(&PluginId("com.example.gone".into())),
            bypassed: false,
            params: BTreeMap::new(),
            state: None,
        };
        let request = CreateRequest {
            slot: &slot,
            rate: SampleRate(48_000),
            channels: 1,
        };
        let count = Arc::new(AtomicUsize::new(0));
        tracing::subscriber::with_default(Warnings(Arc::clone(&count)), || {
            resolver.create(&request).unwrap();
            resolver.create(&request).unwrap();
        });
        assert_eq!(
            count.load(Ordering::Relaxed),
            1,
            "the second compile warned again inside the window"
        );
        std::thread::sleep(Duration::from_millis(1_100));
        tracing::subscriber::with_default(Warnings(Arc::clone(&count)), || {
            resolver.create(&request).unwrap();
        });
        assert_eq!(
            count.load(Ordering::Relaxed),
            2,
            "the warning never came back after the window"
        );
    }
}
