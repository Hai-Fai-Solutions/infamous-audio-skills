# Task 16 — The GUI foundation: sync timer, test harness and theme installation

> This is Task 16 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 16: The GUI foundation: sync timer, test harness and theme installation

**Files:**
- Create: `crates/ui-kit/src/gui/{mod.rs,sync.rs,testing.rs,theme.rs}`
- Modify: `crates/ui-kit/src/lib.rs`

**Interfaces:**
- Consumes: `ThemeId`, `widgets_css` (Task 15); `vizia_core` 0.4.0 (Task 0 verified the APIs).
- Produces (`infamous_ui_kit::gui`, feature `gui`):

```rust
pub const SYNC_INTERVAL: Duration = Duration::from_millis(33);    // about 30 Hz
pub const SCROLL_IDLE: Duration = Duration::from_millis(400);     // wheel idle time that ends a scroll gesture
pub struct SyncTick;                                              // broadcast to every widget of the window
pub fn start_sync(cx: &mut Context);                              // one timer per window: emits SyncTick (Propagation::Subtree from the root)

pub fn install(cx: &mut Context, theme: ThemeId, user_css: Option<PathBuf>);
pub enum ThemeEvent { Select(ThemeId), Reload }
pub struct ThemeManager { /* active theme */ }                    // a Model on the root; impl ThemeManager { pub fn active(&self) -> ThemeId }

// test-only (cfg(test), pub(crate)): a window-less harness
pub struct Harness { pub backend: BackendContext, /* EventManager */ }
impl Harness {
    pub fn new() -> Self;                        pub fn cx(&mut self) -> &mut Context;
    pub fn send<M: Any + Send>(&mut self, target: Entity, message: M);   // deliver to one entity, flush
    pub fn sync(&mut self);                      // deliver a SyncTick to every view, flush
    pub fn set_shift(&mut self, held: bool);     // the fine-adjust modifier for following events
}
```

`install` adds both token sheets, `widgets.css`, then the optional user stylesheet, activates the
theme class on the window root, and builds the `ThemeManager`. The user file is read from disk, so
the composition root can bind any key (say F5 in a debug build) to `ThemeEvent::Reload` to pick up
edits — the kit binds no keys itself; the user stylesheet is loaded last, so it wins. A `user_css`
path that fails to load is ignored: nothing is logged (U14) and no error is returned, so the
composition root should pass a path it has verified.

Two Vizia facts this task depends on (both found by experiment on 2026-10-16):

1. `Context::toggle_class` does nothing on the root entity: the root has no class list and the
   method only edits existing lists. `EventContext::toggle_class` creates the list, so `install`
   activates the theme through `EventContext::new(cx)` inside `cx.with_current(Entity::root(), ..)`.
2. A headless `Context` plus `BackendContext` plus `EventManager::flush_events` is enough to
   deliver `WindowEvent`s to a view and run style resolution; no window, GL or display is needed.

- [ ] **Step 1: Write the failing tests**

Add to `lib.rs`, at the end:

```rust

#[cfg(feature = "gui")]
pub mod gui;
```

`crates/ui-kit/src/gui/mod.rs`:

```rust
//! The Vizia views (feature `gui`).

mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod theme;

pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
```

`crates/ui-kit/src/gui/sync.rs` (declarative glue; exercised by every widget test through
`Harness::sync`):

```rust
//! One timer per window keeps every widget in step with its binding and meter source.

use std::time::Duration;

use vizia_core::prelude::*;

/// How often widgets re-read their bindings (about 30 Hz).
pub const SYNC_INTERVAL: Duration = Duration::from_millis(33);
/// How long the wheel must be idle before a scroll gesture ends.
pub const SCROLL_IDLE: Duration = Duration::from_millis(400);

/// Broadcast to every widget of a window on each sync interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncTick;

impl SyncTick {
    /// The event every sync tick delivers: root-targeted, propagated to the whole subtree.
    /// The timer and the test harness both build their tick through this, so they cannot diverge.
    pub(crate) fn event() -> Event {
        Event::new(Self)
            .target(Entity::root())
            .propagate(Propagation::Subtree)
    }
}

/// Starts the sync timer for the window being built. Call once, from the build closure.
pub fn start_sync(cx: &mut Context) {
    let timer = cx.add_timer(SYNC_INTERVAL, None, |cx, action| {
        if let TimerAction::Tick(_) = action {
            cx.emit_custom(SyncTick::event());
        }
    });
    cx.start_timer(timer);
}
```

`crates/ui-kit/src/gui/testing.rs`:

```rust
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
        self.backend.send_event(super::SyncTick::event());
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
```

> **Deviation (Task 16, 2026-10-18):** `sync` and `set_shift` carry `#[allow(dead_code)]` in the
> snippet above and in the committed code. The plan's scratch verification had the full crate
> (Tasks 17-21's widget tests use both methods), but the incremental build reaches Task 16 alone,
> so the workspace's `-D warnings` clippy gate flags them as never used. The allow is harmless
> once the later tasks land (unlike `#[expect]`, a satisfied `#[allow]` never warns).

`crates/ui-kit/src/gui/theme.rs` (tests only for now):

```rust
//! Installing the shipped themes and switching them at runtime.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::testing::Harness;

    const PROBE: &str = ".probe { background-color: var(--ui-surface); }";

    fn probe_colour(harness: &mut Harness, probe: Entity) -> Color {
        harness.backend.process_style_updates();
        harness
            .cx()
            .with_current(probe, |cx| EventContext::new(cx).background_color())
    }

    #[test]
    fn the_root_class_selects_which_token_set_a_widget_sees() {
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, None);
        harness.cx().add_stylesheet(PROBE).unwrap();
        let probe = Element::new(harness.cx()).class("probe").entity();
        assert_eq!(probe_colour(&mut harness, probe), Color::rgb(0x1b, 0x1d, 0x21));
        harness.send(Entity::root(), ThemeEvent::Select(ThemeId::Light));
        assert_eq!(probe_colour(&mut harness, probe), Color::rgb(0xf4, 0xf5, 0xf7));
    }

    #[test]
    fn a_user_stylesheet_loads_last_and_wins() {
        let dir = std::env::temp_dir().join(format!("ui-kit-theme-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user.css");
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #123456; }").unwrap();
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, Some(path));
        harness.cx().add_stylesheet(PROBE).unwrap();
        let probe = Element::new(harness.cx()).class("probe").entity();
        let colour = probe_colour(&mut harness, probe);
        assert_eq!(colour, Color::rgb(0x12, 0x34, 0x56));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn reload_picks_up_edits_to_the_user_stylesheet() {
        let dir = std::env::temp_dir().join(format!("ui-kit-reload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user.css");
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #123456; }").unwrap();
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, Some(path.clone()));
        harness.cx().add_stylesheet(PROBE).unwrap();
        let probe = Element::new(harness.cx()).class("probe").entity();
        assert_eq!(
            probe_colour(&mut harness, probe),
            Color::rgb(0x12, 0x34, 0x56)
        );
        // Edit the file on disk; nothing changes until the theme is reloaded.
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #654321; }").unwrap();
        harness.send(Entity::root(), ThemeEvent::Reload);
        assert_eq!(
            probe_colour(&mut harness, probe),
            Color::rgb(0x65, 0x43, 0x21)
        );
        std::fs::remove_dir_all(dir).ok();
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --lib gui::` (the first build downloads Skia and takes minutes)
Expected: FAIL to compile: ``cannot find function `install` in this scope`` and
``cannot find type `ThemeEvent` in this scope``.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `gui/theme.rs` with:

```rust
//! Installing the shipped themes and switching them at runtime.

use std::path::PathBuf;

use vizia_core::prelude::*;

use crate::theme::{ThemeId, widgets_css};

/// Adds the widget rules, both token sets and the optional user stylesheet, then activates `theme`.
///
/// Both token sets are always loaded; the active one is chosen by a class on the window root, so
/// switching never has to remove a stylesheet. `user_css` is loaded last and can redefine tokens or
/// restyle any `ui-` class; it is read from disk, so the composition root can bind any key (say F5
/// in a debug build) to [`ThemeEvent::Reload`] to pick up edits — the kit itself binds no keys.
///
/// A `user_css` path that fails to load is ignored: nothing is logged (U14) and no error is
/// returned — the composition root should pass a path it has verified.
pub fn install(cx: &mut Context, theme: ThemeId, user_css: Option<PathBuf>) {
    for id in ThemeId::ALL {
        cx.add_stylesheet(id.tokens()).ok();
    }
    cx.add_stylesheet(widgets_css()).ok();
    if let Some(path) = user_css {
        cx.add_stylesheet(path).ok();
    }
    activate(cx, theme);
    ThemeManager { active: theme }.build(cx);
}

/// Puts exactly the class of `theme` on the window root.
///
/// `Context::toggle_class` silently does nothing on an entity without a class list, and the root
/// has none, so this goes through an `EventContext`, which creates the list.
fn activate(cx: &mut Context, theme: ThemeId) {
    cx.with_current(Entity::root(), |cx| {
        let mut cx = EventContext::new(cx);
        for id in ThemeId::ALL {
            cx.toggle_class(id.class(), id == theme);
        }
    });
}

/// Events understood by the [`ThemeManager`] model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeEvent {
    /// Switch to another shipped theme.
    Select(ThemeId),
    /// Re-read the file-backed stylesheets.
    Reload,
}

/// The model that owns the active theme; emit [`ThemeEvent`]s to it.
pub struct ThemeManager {
    active: ThemeId,
}

impl ThemeManager {
    /// The active theme.
    pub fn active(&self) -> ThemeId {
        self.active
    }
}

impl Model for ThemeManager {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|e: &ThemeEvent, _| match e {
            ThemeEvent::Select(theme) => {
                self.active = *theme;
                cx.with_current(Entity::root(), |cx| {
                    for id in ThemeId::ALL {
                        cx.toggle_class(id.class(), id == *theme);
                    }
                });
            }
            ThemeEvent::Reload => {
                cx.reload_styles().ok();
            }
        });
    }
}
```

- [ ] **Step 4: Run to verify success**

Run: `cargo test -p infamous-ui-kit`
Expected: PASS: 99 unit tests (96 + 3 gui theme) and 5 `theme_contract` tests.
`the_root_class_selects_which_token_set_a_widget_sees` is the proof for decision U13: a probe
element styled `background-color: var(--ui-surface)` resolves to `#1b1d21` under the dark class and
to `#f4f5f7` after `ThemeEvent::Select(ThemeId::Light)`.

- [ ] **Step 5: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add theme installation, the sync timer and a window-less test harness"
```

**Expected output:** `rs-check` green; one commit.
