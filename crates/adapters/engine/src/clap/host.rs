//! The host side of the CLAP callbacks: what a plugin may ask of us while it runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};

use clack_extensions::latency::{HostLatency, HostLatencyImpl};
use clack_extensions::params::{
    HostParams, HostParamsImplMainThread, HostParamsImplShared, ParamClearFlags, ParamRescanFlags,
};
use clack_extensions::state::{HostState, HostStateImpl};
use clack_host::prelude::*;
use std::sync::atomic::Ordering;

/// Facts shared by the callbacks, the control (main thread) and the effect (audio thread).
#[derive(Default)]
pub(super) struct Flags {
    /// The plugin asked to be restarted (new latency, new ports, ...).
    pub restart: AtomicBool,
    /// The plugin asked for `on_main_thread` to be called.
    pub callback: AtomicBool,
    /// The plugin's state changed on its own.
    pub state_dirty: AtomicBool,
    /// The plugin asked for a parameter flush (`request_flush`): it has parameter output events
    /// but expects no `process` call. Consumed by `ClapEffect::flush_params`.
    pub flush: AtomicBool,
    /// Number of `process` calls that failed so far.
    pub failures: AtomicU64,
    /// Parameter changes dropped because their id was not a valid CLAP id.
    pub dropped_changes: AtomicU64,
}

/// Thread-safe part of the host handlers.
pub(super) struct HostShared {
    pub flags: Arc<Flags>,
}

impl<'a> SharedHandler<'a> for HostShared {
    fn request_restart(&self) {
        self.flags.restart.store(true, Ordering::Release);
    }

    fn request_process(&self) {
        // The engine calls `process` every block, whether or not the plugin asked for it.
    }

    fn request_callback(&self) {
        self.flags.callback.store(true, Ordering::Release);
    }
}

impl HostParamsImplShared for HostShared {
    fn request_flush(&self) {
        // Answered by the audio thread: `process` gives the plugin its output opportunity
        // every block, and `ClapEffect::flush_params` runs a flush while the engine is paused.
        self.flags.flush.store(true, Ordering::Release);
    }
}

/// Main-thread part of the host handlers.
pub(super) struct HostMain<'a> {
    shared: &'a HostShared,
}

impl<'a> HostMain<'a> {
    pub fn new(shared: &'a HostShared) -> Self {
        Self { shared }
    }
}

impl<'a> MainThreadHandler<'a> for HostMain<'a> {}

impl HostLatencyImpl for HostMain<'_> {
    fn changed(&self) {
        // A new latency only applies after a restart, which is what rebuilding the effect does.
        self.shared.flags.restart.store(true, Ordering::Release);
    }
}

impl HostStateImpl for HostMain<'_> {
    fn mark_dirty(&self) {
        self.shared.flags.state_dirty.store(true, Ordering::Release);
    }
}

impl HostParamsImplMainThread for HostMain<'_> {
    fn rescan(&self, _flags: ParamRescanFlags) {
        // The parameter list is read again whenever it is asked for.
    }

    fn clear(&self, _param_id: ClapId, _flags: ParamClearFlags) {}
}

/// The handler set of every plugin instance of this host.
pub(super) struct Host;

impl HostHandlers for Host {
    type Shared<'a> = HostShared;
    type MainThread<'a> = HostMain<'a>;
    type AudioProcessor<'a> = ();

    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &Self::Shared<'_>) {
        builder
            .register::<HostLatency>()
            .register::<HostParams>()
            .register::<HostState>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review finding I3: a plugin's request for a parameter flush used to vanish.
    #[test]
    fn request_flush_raises_the_flag_for_the_audio_thread() {
        let flags = Arc::new(Flags::default());
        let shared = HostShared {
            flags: Arc::clone(&flags),
        };
        assert!(!flags.flush.load(Ordering::Acquire));
        shared.request_flush();
        assert!(flags.flush.load(Ordering::Acquire));
    }
}
