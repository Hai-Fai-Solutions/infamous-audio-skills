# Task 6 — I5 (a, c, d): read-your-writes — trait rule, conformance helper, settle window

> Task 6 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 2 · **Can run in parallel with:** Tasks 5, 7, 8 · **Shared files:** `binding/mod.rs` (**B**), `input/dial/mod.rs` and `input/slider.rs` (**M**, first edit — Tasks 9, 10, 14, 15, 20 follow)
> **Gates:** Tasks 9, 10 · **Decision D2: both** (the binding owns it, the kit defends)

**The gap.** After `End`, the next 30 Hz tick adopts `binding.normalized()` (`dial.rs:119`). For the planned app
binding (commands through `Application::execute`, `normalized()` fed from engine events — spec §3) the value
read right after release can still be the *old* one for one or more ticks, so the dial snaps back and then
forward. The trait says only "current value as seen by the host or the application". Also unspecified:
(c) `meta()` is cloned once at build, so a CLAP parameter-info change never reaches a widget; (d) whether
`normalized()` is plain or modulated.

**Files:**
- Modify: `crates/ui-kit/src/binding/traits.rs` (contract text)
- Create: `crates/ui-kit/src/binding/conformance.rs`; modify `binding/mod.rs` (`pub mod conformance;`)
- Modify: `crates/ui-kit/src/binding/memory.rs` (a `lag(ticks)` option so tests can model a slow binding)
- Create: `crates/ui-kit/src/input/settle.rs`; modify `input/mod.rs` (`mod settle;`)
- Modify: `crates/ui-kit/src/input/dial/mod.rs`, `input/slider.rs`, `model/toggle.rs`, `model/selector.rs`

**Interfaces (Produces):**

```rust
// binding/conformance.rs — usable by any ParamBinding implementer's own tests
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConformanceError {
    #[error("normalized() after set_normalized({written}) returned {read}: bindings must report the written value until the host says otherwise")]
    NotReadYourWrites { written: f32, read: f32 },
    #[error("a gesture did not pair: {0}")] Unpaired(&'static str),
}
pub fn check(binding: &dyn ParamBinding) -> Result<(), ConformanceError>;

// input/settle.rs (crate-private)
pub(crate) const SETTLE_TICKS: u8 = 8;          // 8 × 33 ms ≈ 250 ms
pub(crate) struct Settle { /* last_written: Option<Normalized>, ticks_left: u8 */ }
impl Settle {
    pub(crate) fn wrote(&mut self, value: Normalized);       // call on every Set effect
    pub(crate) fn ended(&mut self);                           // call on End: starts the window
    /// `true` when `host` must be adopted; counts one tick of the window per call.
    pub(crate) fn accept(&mut self, host: Normalized) -> bool;
}
```

Contract for `accept`: outside a window → `true`. Inside it: if `host` equals `last_written` (|Δ| < 1e-6) the
window ends and → `true`; otherwise one tick is consumed and → `false`; after `SETTLE_TICKS` ticks the window
ends and the host value wins (a binding that really changed the value gets through). `wrote` during a window
cancels it (a new gesture). Time is counted in calls (one per sync tick) — deterministic, no clock.

- [ ] **Step 1: Write the failing tests**

`settle.rs`: `outside_a_window_everything_is_accepted`; `a_stale_value_is_ignored_for_the_window`;
`the_written_value_ends_the_window_early`; `a_different_value_wins_after_the_window`;
`a_new_write_cancels_the_window`.

`conformance.rs`: `memory_binding_conforms`; `a_binding_that_reports_the_old_value_fails` (a private
`StaleBinding` in the test module whose `normalized()` ignores writes → `NotReadYourWrites`);
`an_unpaired_binding_fails`.

Per model (dial, slider, toggle, selector — one test each, in the model's module):
`after_release_a_stale_host_value_does_not_snap_the_control_back` — drive Begin/Set(0.8)/End through the
model, then call `set_host_value(old)` once and assert `value()` is still 0.8; call it `SETTLE_TICKS` more
times and assert it finally becomes `old`.

- [ ] **Step 2: Run — expect FAIL** (compile: modules missing).

- [ ] **Step 3: Implement**

1. Write the contract into `ParamBinding`'s doc comment: (a) **`normalized()` must return the value last
   passed to `set_normalized` (or the host's value, if the host moved it since) without waiting for any
   round trip**; bindings backed by a command queue keep an optimistic local copy. (c) `meta()` is read once
   when the widget is built and treated as immutable — a binding whose parameter info changes must rebuild
   the widget. (d) `normalized()` is the **plain** (unmodulated) value; modulation, if any, is not shown by
   v1 widgets. Point to `binding::conformance::check`.
2. `conformance::check`: `begin_gesture`, `set_normalized(0.25)`, assert `normalized() ≈ 0.25`,
   `end_gesture`, assert still ≈ 0.25; assert `begin`/`end` return `Ok` and a second `end` without `begin` is
   not required to fail (do not over-specify).
3. `Settle` as specified; wire it into the four models: `wrote` where a `Set` effect is produced, `ended` on
   `End`, `accept` as the first line of `set_host_value`.

- [ ] **Step 4: Gates**: `cargo test -p infamous-ui-kit`, `--no-default-features`, clippy, `cargo doc -D warnings`.
Existing tests must pass untouched; if one asserts an immediate host adoption right after `End`, that test
documents the old snap-back — adjust it to the new contract and say so in the commit body.

- [ ] **Step 5: Mutation checks.** (a) `accept` always `true` → every model test and the window tests fail.
(b) `ended` does nothing → `a_stale_value_is_ignored_for_the_window` fails. Restore from copies.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit
git commit -m "feat(ui-kit): document read-your-writes, ship a conformance check, settle after release (review I5)"
```
