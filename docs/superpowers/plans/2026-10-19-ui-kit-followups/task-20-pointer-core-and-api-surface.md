# Task 20 — P1, P8: one pointer-gesture core, and a smaller public surface

> Task 20 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Tasks 14, 15 · **Can run in parallel with:** Tasks 17, 19 · **Shared files:** `input/dial/*`, `input/slider.rs` (**M**: last edit), `input/mod.rs`
> **A pure refactor:** no behaviour changes. Every existing test passes untouched.

**The gaps.** (P1) `DialModel` and `SliderModel` duplicate `set_host_value`, `set_enabled`, `move_to`,
double-click and key handling. (P8) the glob `pub use continuous::*` in `input/mod.rs` exposes tuning
constants and `fine_factor` as public API; `ParamKind::Choice(Vec<String>)` clones option lists per widget
(accepted, recorded in Task 21 — do not change it here).

**Files:**
- Create: `crates/ui-kit/src/input/scalar.rs` (the shared core)
- Modify: `crates/ui-kit/src/input/dial/mod.rs`, `input/slider.rs`, `input/continuous.rs`, `input/mod.rs`

**Interfaces (Produces, crate-private):**

```rust
/// What every continuous control shares: the bound parameter's metadata, the value, the gesture tracker,
/// the settle window (Task 6), the enabled flag.
pub(crate) struct Scalar { /* meta, value, tracker, settle, enabled */ }
impl Scalar {
    pub(crate) fn new(meta: ParamMeta) -> Self;
    pub(crate) fn set_host_value(&mut self, v: Normalized);
    pub(crate) fn set_enabled(&mut self, enabled: bool) -> Vec<Effect>;
    pub(crate) fn move_to(&mut self, target: Normalized, out: &mut Vec<Effect>);   // inside an open gesture
    pub(crate) fn complete(&mut self, target: Normalized) -> Vec<Effect>;          // key / double-click / Set: Begin, Set, End
    pub(crate) fn key(&mut self, key: ControlKey, fine: bool) -> Vec<Effect>;
    pub(crate) fn reset(&mut self) -> Vec<Effect>;                                  // double-click to default
}
```

Adapt names to what the two models really share (read both first); the point is the *list* of duplicated
operations, not these exact signatures. Keep everything model-specific (drag maths, stepped travel, track
fractions, wheel idle) in the models.

- [ ] **Step 1: Characterize.** Run `cargo test -p infamous-ui-kit --no-default-features` and record the
count (it must be identical at the end, plus any tests you add for `Scalar`). Write a short list of the
duplicated functions with their line numbers in the commit body before you start.

- [ ] **Step 2: Write tests for `Scalar`** that restate the shared behaviour once (key steps and fine steps,
reset to default, `complete` is Begin/Set/End, disabling mid-gesture ends it, the settle window applies).
They are green on arrival *only after* Step 3 exists, so they start as compile errors — that is the red step.

- [ ] **Step 3: Extract and delegate.** Move the shared code behind `Scalar`; make `DialModel` and
`SliderModel` hold one. Run the whole suite after **each** model, not once at the end.

- [ ] **Step 4: P8.** Replace `pub use continuous::*` with an explicit list: keep public what `gui/*`, the
gallery, the docs or Task 19's harness use (`ControlKey`, `key_target`, `SCROLL_PER_NOTCH`…); make the
tuning constants and `fine_factor` `pub(crate)` unless something outside the crate uses them. Let the
compiler (and `cargo build --workspace`) list the fallout; for each item you narrow, name the user you
checked in the commit body.

- [ ] **Step 5: Gates**: `cargo test -p infamous-ui-kit` + `--no-default-features` (counts unchanged +
`Scalar` tests), clippy, `cargo doc -D warnings`, `cargo build --workspace`.

- [ ] **Step 6: Mutation check:** break `Scalar::key`'s fine factor → both the dial and the slider key tests
fail (proves both go through the shared code). Restore from the copy.

- [ ] **Step 7: Commit**

```bash
git add crates/ui-kit
git commit -m "refactor(ui-kit): share the scalar control core between dial and slider, narrow the input exports (review P1, P8)"
```
