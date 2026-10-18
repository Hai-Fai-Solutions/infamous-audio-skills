//! A window-less harness: build views in a plain `Context` and feed them events.

use std::any::Any;

use vizia_core::backend::BackendContext;
use vizia_core::events::EventManager;
use vizia_core::prelude::*;

/// Owns a context and an event manager; events are delivered with [`Harness::send`].
pub struct Harness {
    /// The backend context wrapping the headless `Context`.
    pub backend: BackendContext,
    manager: EventManager,
}

impl Harness {
    /// A fresh harness with an empty view tree.
    pub fn new() -> Self {
        Self {
            backend: BackendContext::new(Context::default()),
            manager: EventManager::new(),
        }
    }

    /// The context to build views into.
    pub fn cx(&mut self) -> &mut Context {
        self.backend.context()
    }

    /// Delivers `message` to `target` only, then runs the event loop until it is quiet.
    pub fn send<M: Any + Send>(&mut self, target: Entity, message: M) {
        self.backend.context().emit_to(target, message);
        self.flush();
    }

    /// Delivers a [`SyncTick`](super::SyncTick) to every view.
    // Used by the widget tests of Tasks 17-21; the dead-code lint would fire until they land.
    #[allow(dead_code)]
    pub fn sync(&mut self) {
        self.backend.send_event(
            Event::new(super::SyncTick)
                .target(Entity::root())
                .propagate(Propagation::Subtree),
        );
        self.flush();
    }

    /// Holds or releases the Shift key for the following events.
    // Used by the widget tests of Tasks 17-21; the dead-code lint would fire until they land.
    #[allow(dead_code)]
    pub fn set_shift(&mut self, held: bool) {
        *self.backend.modifiers() = if held {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        };
    }

    fn flush(&mut self) {
        self.manager.flush_events(self.backend.context(), |_| {});
    }
}

impl Default for Harness {
    fn default() -> Self {
        Self::new()
    }
}
