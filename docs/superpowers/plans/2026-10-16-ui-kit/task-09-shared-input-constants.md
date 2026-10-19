# Task 9 — Shared input constants and key handling

> This is Task 9 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 9: Shared input constants and key handling

**Files:**
- Create: `crates/ui-kit/src/input/continuous.rs`
- Modify: `crates/ui-kit/src/input/mod.rs`

**Interfaces:**
- Consumes: `Normalized` (Task 4).
- Produces (`infamous_ui_kit::input`), shared by the dial (Task 10) and the slider (Task 12):

```rust
pub const DRAG_PER_PIXEL: f32 = 1.0 / 200.0;    // normalised change per pixel of vertical drag
pub const FINE_FACTOR: f32 = 0.1;               // multiplier while the fine-adjust modifier is held
pub const SCROLL_PER_NOTCH: f32 = 0.01;
pub const KEY_STEP: f32 = 0.01;                 // arrow keys
pub const KEY_PAGE: f32 = 0.1;                  // Page keys
pub const STEPPED_PIXELS_PER_STEP: f32 = 24.0;       // stepped dial drag
pub const STEPPED_FINE_PIXELS_PER_STEP: f32 = 48.0;
pub enum ControlKey { Up, Down, PageUp, PageDown, Home, End }     // Debug, Clone, Copy, PartialEq, Eq
pub fn fine_factor(fine: bool) -> f32;                             // FINE_FACTOR or 1
pub fn key_target(current: Normalized, key: ControlKey, fine: bool) -> Normalized;
```

`key_target`: Up/Down move by `KEY_STEP`, PageUp/PageDown by `KEY_PAGE` (both scaled by the fine
factor), Home is `Normalized::MIN`, End is `Normalized::MAX` (the fine modifier does not scale
them); the result is clamped. The view maps Left/Right to Down/Up.

- [ ] **Step 1: Write the failing tests**

Replace `crates/ui-kit/src/input/mod.rs` with:

```rust
//! Input handling as pure state machines: window events in, binding effects out.

mod continuous;
mod controller;
mod effect;
mod gesture;

pub use continuous::*;
pub use controller::{Controller, ErrorHandler};
pub use effect::Effect;
pub use gesture::GestureTracker;
```

`crates/ui-kit/src/input/continuous.rs` (tests only for now):

```rust
//! Constants and key handling shared by the dial and the slider.

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Normalized, b: f32) {
        assert!((a.get() - b).abs() < 1e-6, "{} != {b}", a.get());
    }

    #[test]
    fn arrows_page_and_ends() {
        let mid = Normalized::new(0.5);
        close(key_target(mid, ControlKey::Up, false), 0.51);
        close(key_target(mid, ControlKey::Down, false), 0.49);
        close(key_target(mid, ControlKey::PageUp, false), 0.6);
        close(key_target(mid, ControlKey::PageDown, false), 0.4);
        close(key_target(mid, ControlKey::Home, false), 0.0);
        close(key_target(mid, ControlKey::End, false), 1.0);
    }

    #[test]
    fn the_fine_modifier_scales_arrows_and_pages_but_not_the_ends() {
        let mid = Normalized::new(0.5);
        close(key_target(mid, ControlKey::Up, true), 0.501);
        close(key_target(mid, ControlKey::PageUp, true), 0.51);
        close(key_target(mid, ControlKey::End, true), 1.0);
    }

    #[test]
    fn keys_clamp_at_the_ends() {
        close(key_target(Normalized::MAX, ControlKey::Up, false), 1.0);
        close(
            key_target(Normalized::MIN, ControlKey::PageDown, false),
            0.0,
        );
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features input::continuous`
Expected: FAIL to compile: ``cannot find function `key_target` in this scope`` and
``cannot find type `ControlKey` in this scope``.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `continuous.rs` with:

```rust
//! Constants and key handling shared by the dial and the slider.

use crate::value::Normalized;

/// Normalised change per pixel of vertical drag on a continuous dial (full range in 200 px).
pub const DRAG_PER_PIXEL: f32 = 1.0 / 200.0;
/// Multiplier applied while the fine-adjust modifier is held.
pub const FINE_FACTOR: f32 = 0.1;
/// Normalised change per scroll notch.
pub const SCROLL_PER_NOTCH: f32 = 0.01;
/// Normalised change per arrow key press.
pub const KEY_STEP: f32 = 0.01;
/// Normalised change per Page key press.
pub const KEY_PAGE: f32 = 0.1;
/// Drag distance that moves a stepped dial by one step.
pub const STEPPED_PIXELS_PER_STEP: f32 = 24.0;
/// Drag distance per step while the fine-adjust modifier is held: twice
/// [`STEPPED_PIXELS_PER_STEP`](STEPPED_PIXELS_PER_STEP), i.e. fine halves the drag sensitivity.
pub const STEPPED_FINE_PIXELS_PER_STEP: f32 = 48.0;

/// Keys every control understands. The view maps Left/Right to Down/Up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKey {
    /// Arrow up or right.
    Up,
    /// Arrow down or left.
    Down,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Home: the minimum.
    Home,
    /// End: the maximum.
    End,
}

/// `FINE_FACTOR` when `fine`, otherwise 1.
pub fn fine_factor(fine: bool) -> f32 {
    if fine { FINE_FACTOR } else { 1.0 }
}

/// Where a key press takes a continuous control that is at `current`.
pub fn key_target(current: Normalized, key: ControlKey, fine: bool) -> Normalized {
    let factor = fine_factor(fine);
    match key {
        ControlKey::Up => current.offset(KEY_STEP * factor),
        ControlKey::Down => current.offset(-KEY_STEP * factor),
        ControlKey::PageUp => current.offset(KEY_PAGE * factor),
        ControlKey::PageDown => current.offset(-KEY_PAGE * factor),
        ControlKey::Home => Normalized::MIN,
        ControlKey::End => Normalized::MAX,
    }
}
```

- [ ] **Step 4: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features`
Expected: PASS, 40 tests (37 + 3).

- [ ] **Step 5: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the shared drag, scroll and key constants"
```

**Expected output:** `rs-check` green; one commit.
