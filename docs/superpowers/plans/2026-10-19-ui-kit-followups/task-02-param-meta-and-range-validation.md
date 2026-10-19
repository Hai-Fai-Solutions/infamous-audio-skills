# Task 2 — M4, M1 (range): `ParamMeta` private fields, `MetaError`, `ValueRange` validation

> Task 2 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** Tasks 1, 3, 4 · **Shared files:** `binding/mod.rs` (**B**), `apps/gallery/src/main.rs` (**G**, first of three edits)
> **Gates:** Tasks 5, 6, 9–12 · **Breaking change (decision D7):** accessors replace public fields

**The gaps.** (M4) `ParamMeta` has public fields, so a hand-built meta can disagree with itself: `Stepped(steps)`
with a range that is not first..last collapses every step; `default_plain` is never validated; the choice
constructor reports a one-option list as `RangeError::Bounds` ("range bounds must be finite and min < max"),
which is misleading. (M1, range half) `ValueRange::linear(-3e38, 3e38)` is accepted and `to_plain(0.5)` is
`inf`; `new(1e-38, 3e38, Logarithmic)` gives `inf`; `Power(1e-30)`/`Power(1e30)` break the round trip.

**Files:**
- Modify: `crates/ui-kit/src/value/range.rs` (validation, new `RangeError` variants)
- Modify: `crates/ui-kit/src/binding/meta.rs`, `binding/mod.rs`, `binding/memory.rs`
- Modify (accessor ripple, mechanical): `input/dial/mod.rs`, `input/slider.rs`, `model/selector.rs`,
  `gui/{dial,slider,selector,panel,toggle}.rs`, `apps/gallery/src/main.rs`, doc examples
- Test: unit tests in `range.rs` and `meta.rs`

**Interfaces (Produces):**

```rust
// value/range.rs
pub enum RangeError { Bounds, Span /* (max-min) or (max/min) not finite */, Exponent /* outside 1e-3..=1e3 */ }
// ValueRange::new additionally rejects: !(max - min).is_finite(); Logarithmic with !(max / min).is_finite();
// Power(e) with !e.is_finite() || e < 1e-3 || e > 1e3.

// binding/meta.rs
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MetaError {
    #[error("parameter id is empty")] EmptyId,
    #[error("parameter name is empty")] EmptyName,
    #[error("invalid range: {0}")] Range(#[from] RangeError),
    #[error("default {0} is outside the range")] DefaultOutsideRange(f32), // NaN also lands here
    #[error("steps do not span the range")] StepsOutsideRange,
    #[error("a choice needs at least two options")] TooFewOptions,
    #[error("default index {0} is not an option")] DefaultIndex(usize),
}
impl ParamMeta {
    pub fn id(&self) -> &str;     pub fn name(&self) -> &str;
    pub fn kind(&self) -> &ParamKind;  pub fn range(&self) -> &ValueRange;
    pub fn default_plain(&self) -> f32; pub fn format(&self) -> &ValueFormat;
    // constructors keep their names and arguments but return Result<Self, MetaError>:
    pub fn continuous(..) -> Result<Self, MetaError>;  pub fn stepped(..) -> Result<Self, MetaError>;
    pub fn toggle(..) -> Result<Self, MetaError>;      pub fn choice(..) -> Result<Self, MetaError>;
}
```

Use the field names the code really has (read `meta.rs`); the list above is the contract, not a rename.
`default_normalized()` and `display()` keep their meaning.

- [ ] **Step 1: Write the failing tests**

In `range.rs` (probed values from the review):

```rust
#[test] fn a_span_that_overflows_is_rejected() { assert_eq!(ValueRange::linear(-3e38, 3e38), Err(RangeError::Span)); }
#[test] fn a_log_ratio_that_overflows_is_rejected() { assert_eq!(ValueRange::new(1e-38, 3e38, Scale::Logarithmic), Err(RangeError::Span)); }
#[test] fn an_extreme_power_exponent_is_rejected() {
    for e in [1e-30, 1e30, f32::NAN, f32::INFINITY] { assert_eq!(ValueRange::new(0.0, 1.0, Scale::Power(e)), Err(RangeError::Exponent)); }
}
#[test] fn a_sane_power_round_trips() { /* Power(0.5) and Power(3.0): to_normalized(to_plain(x)) ≈ x for x in 0..=1 step 0.1 */ }
```

In `meta.rs`: `an_empty_id_or_name_is_rejected`, `a_default_outside_the_range_is_rejected` (incl. NaN),
`steps_must_span_the_range`, `a_choice_needs_two_options` (asserts `TooFewOptions`, **not** `Range(Bounds)`),
`a_choice_default_index_must_exist`, `the_accessors_return_what_was_given`.

- [ ] **Step 2: Run — expect FAIL**: compile errors for the new variants/accessors/`Result` returns.

- [ ] **Step 3: Implement.** Make the fields private; add the accessors; validate in the constructors; add the
range checks. Then fix every call site the compiler lists: `ParamMeta::x(..)` calls gain `?`/`.unwrap()` (test
code) or a handled error (gallery builds its parameters in `main`; keep `unwrap_or(ValueRange::UNIT)` there
out of it — Task 18 owns that cleanup, so here use `.expect` only in `#[cfg(test)]`; in `main.rs` thread the
error to `main`'s existing `Result`/exit path, or make a local `fn param(..) -> ParamMeta` that prints the
error and exits with code 2 — whichever the file already does).

- [ ] **Step 4: Run all gates**: `cargo test -p infamous-ui-kit` and `--no-default-features` (counts rise by
your new tests only), `cargo build -p infamous-gallery`, clippy, `cargo doc -p infamous-ui-kit -D warnings`.

- [ ] **Step 5: Mutation checks.** (a) Remove the `StepsOutsideRange` check → its test fails. (b) Change the
`Span` check to `true` (never reject) → `a_span_that_overflows…` fails. Restore from copies.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit apps/gallery
git commit -m "feat(ui-kit)!: validated ParamMeta with private fields and bounded ValueRange (review M4, M1)"
```

Body: breaking change; lists the accessor names; red step and both mutation checks seen.
