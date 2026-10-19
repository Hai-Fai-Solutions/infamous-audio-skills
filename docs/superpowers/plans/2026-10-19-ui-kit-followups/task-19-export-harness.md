# Task 19 — D8, M15 (dead_code): export the harness behind `test-support`

> Task 19 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Tasks 1, 9, 10, 11, 12 · **Can run in parallel with:** Tasks 17, 20 · **Shared files:** `gui/mod.rs` (**R**, one line), ui-kit `Cargo.toml`, `lib.rs`
> **Gates:** Task 18 · **Decision D8:** yes, feature `test-support`

**The gap.** `Harness` is `#[cfg(test)] pub(crate)`, so downstream crates (the app shell, plugin editors, the
gallery) cannot test their own panels; and `gui/testing.rs:37–48` still carries `#[allow(dead_code)]` with
comments saying "until the widget tests land" — they have landed.

**Files:**
- Modify: `crates/ui-kit/Cargo.toml` (feature), `crates/ui-kit/src/gui/mod.rs`, `crates/ui-kit/src/gui/testing.rs` (docs, remove the allows)
- Create: `crates/ui-kit/tests/harness_export.rs`
- Modify: `mise.toml` only if the new test is not already covered by `--all-features` (it is: `rs-check` runs `--all-features`) — then leave it

**Interfaces (Produces):**

```toml
[features]
default = ["gui"]
gui = ["dep:vizia_core"]
test-support = ["gui"]          # exports `infamous_ui_kit::gui::testing::Harness`
```

```rust
#[cfg(any(test, feature = "test-support"))] pub mod testing;     // in gui/mod.rs (was `#[cfg(test)] mod testing;`)
```

- [ ] **Step 1: Write the failing test** `crates/ui-kit/tests/harness_export.rs`:

```rust
#![cfg(feature = "test-support")]
//! A downstream crate can build a widget and drive it with the exported harness, using public API only.
use std::rc::Rc;
use infamous_ui_kit::binding::{BindingCall, MemoryBinding, ParamMeta};
use infamous_ui_kit::gui::{Toggle, testing::Harness};
use infamous_ui_kit::input::Controller;

#[test]
fn a_downstream_test_can_click_a_toggle() {
    let mut harness = Harness::new();
    let binding = Rc::new(MemoryBinding::new(ParamMeta::toggle("bypass", "Bypass", false).unwrap()));
    let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
    harness.set_bounds(toggle, /* a 80×24 box */);
    harness.click_at(10.0, 10.0);
    assert_eq!(binding.calls().first(), Some(&BindingCall::Begin));
}
```

- [ ] **Step 2: Run — expect FAIL**: `cargo test -p infamous-ui-kit --features test-support --test harness_export`
→ unresolved import `gui::testing` / no such feature.

- [ ] **Step 3: Implement.** Add the feature; change the module declaration; delete both `#[allow(dead_code)]`
and their comments; replace the type's doc with a short usage guide (build, route, `sync`, what the harness does
**not** do: no layout, no rendering); make every item the test uses `pub`. Anything the test could not reach
without `pub(crate)` access is an API gap — widen it deliberately and say so in the commit body.

- [ ] **Step 4: Gates**: `cargo test -p infamous-ui-kit --features test-support`, default features,
`--no-default-features` (must not compile `testing`), clippy with and without the feature,
`cargo doc -D warnings`; `mise run ui-kit-headless` (the headless tree must still show no Vizia/Skia — the
feature is off there).

- [ ] **Step 5: Mutation check:** remove `test-support` from the `cfg` → the integration test fails to
compile. Restore from the copy.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit
git commit -m "feat(ui-kit): export the test harness behind test-support (review D8, M15)"
```
