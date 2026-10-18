# Task 9 — M10: a parameter edit reaches every copy of a plugin or none

> Task 9 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 (V2, V9) · **Can run in parallel with:** Tasks 1–8 except those touching `clap/control.rs` · **Shared files (append conflicts possible):** `crates/adapters/engine/src/effect_control.rs`, `clap/control.rs`, `clap/placeholder.rs`
> **Gates sub-project 4:** no (advised before app-shell Task 31, the parameter panel)

**The gap (review M10 / G10).** An effect that can only run on one channel runs as *several copies* on a
stereo signal; `SlotControls` holds one control per copy and `set_param` applies an edit to all of them.
Today it validates on the primary copy, applies there, then applies to the others one by one. If a later
copy then fails — its change queue (`rtrb`, 256 entries) is full — the copies already hold different values
and the user gets an error that says "retry". The retry moves the first copies a second time. The copies
silently disagree until a successful edit overwrites them.

**The fix.** A check-only call on the control trait: `EffectControl::check_param(id, value)`. It does what
`set_param` does up to the point of changing anything — the id exists, the value is finite, the queue has a
free slot — and changes nothing. `SlotControls::set_param` first checks **every** copy and only then applies;
a failing check names the copy and nothing has moved. After all checks passed, the application cannot fail:
each control is the only producer of its queue and `!Send` (a free slot read by the check stays free;
the audio thread only frees more — `api-inventory.md` V9). The old "copies may disagree, retry" error
text stays as a defensive branch for a violated invariant.

**Files:**
- Modify: `crates/adapters/engine/src/effect_control.rs` (trait method, `SlotControls::set_param`, tests `Counting`/`SecondOnly`)
- Modify: `crates/adapters/engine/src/clap/control.rs` (`prepare`, `check_param`, `set_param`)
- Modify: `crates/adapters/engine/src/clap/placeholder.rs` (`check_param`)
- Modify: `crates/adapters/engine/src/chain.rs:~513` (`NoControl`), `crates/adapters/engine/src/engine.rs:~1333` (`FakeControl`)
- Test: `effect_control.rs` `mod tests`, `tests/clap_params.rs`

**Interfaces:**
- Consumes: `rtrb::Producer::slots()` (free slots, `api-inventory.md` V2), `ControlError`.
- Produces: required trait method `EffectControl::check_param(&mut self, id: u32, value: f64) -> Result<(), ControlError>`
  — "would `set_param(id, value)` be accepted right now? Changes nothing; if it says yes, the same call to `set_param`
  succeeds as long as nothing else was queued on this control in between." Behaviour of `SlotControls::set_param`:
  all-or-none.

- [ ] **Step 1: Write the failing tests**

In `effect_control.rs` `mod tests`: both fakes gain a `check_param`. `Counting` accepts; `SecondOnly`
rejects exactly like its `set_param`:

```rust
        fn check_param(&mut self, _id: u32, _value: f64) -> Result<(), ControlError> {
            Ok(())
        }
```
(in `Counting`) and
```rust
        fn check_param(&mut self, id: u32, value: f64) -> Result<(), ControlError> {
            Err(ControlError(format!("copy rejected {id} at {value}")))
        }
```
(in `SecondOnly`; it no longer needs to set `diverges` in `set_param`, keep that line — it documents that
`set_param` must not be reached). Replace the test `a_later_copy_failing_says_the_copies_may_disagree` by

```rust
    /// Review finding M10: a copy that cannot take the change must stop it before *any* copy
    /// moves; the old behaviour applied it to the first copy and then reported a divergence.
    #[test]
    fn a_later_copy_that_cannot_take_the_change_stops_it_before_any_copy_moves() {
        let sets = Rc::new(Cell::new(0));
        let diverged = Rc::new(Cell::new(false));
        let mut controls = SlotControls::new(Box::new(Counting { sets: sets.clone() }));
        controls.push(Box::new(SecondOnly {
            diverges: diverged.clone(),
        }));
        let error = controls.set_param(99, 0.5).unwrap_err();
        assert!(error.0.contains("copy 1 of 2"), "the error must name the copy: {error}");
        assert!(error.0.contains("99"), "{error}");
        assert_eq!(sets.get(), 0, "the first copy moved although the second could not follow");
        assert!(!diverged.get(), "no copy may be applied to after a failed check");
    }
```

Add the trait method to the other three implementers *as a stub that makes them compile* only in Step 3 —
for now just write the tests. In `tests/clap_params.rs` add (next to `a_full_queue_is_an_error_instead_of_a_wait`):

```rust
/// `check_param` is the all-or-none gate: it fails exactly when `set_param` would, and it
/// never queues anything itself.
#[test]
fn check_param_fails_on_a_full_queue_without_changing_anything() {
    let CreatedEffect {
        mut effect,
        control,
    } = create();
    let mut control = control.unwrap();
    let wet = named(control.as_mut(), "Wet");
    assert!(control.check_param(wet.id, 0.5).is_ok());
    assert!(control.check_param(12_345, 0.5).is_err(), "an unknown id");
    assert!(control.check_param(wet.id, f64::NAN).is_err(), "a non-finite value");

    // Fill the queue: no block runs, so nothing drains it.
    let mut queued = 0;
    while control.set_param(wet.id, f64::from(queued % 2)).is_ok() {
        queued += 1;
        assert!(queued < 10_000, "the queue never filled up");
    }
    assert!(control.check_param(wet.id, 0.5).is_err(), "the queue is full");
    // A check that failed queued nothing and a check that passes would not either: after one
    // block drains the queue, checks pass again and `set_param` succeeds.
    let mut block = vec![0.1_f32; 256];
    effect.process(&mut [&mut block]);
    assert!(control.check_param(wet.id, 0.5).is_ok());
    assert!(control.set_param(wet.id, 0.5).is_ok());
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile — `check_param` is not a member of trait `EffectControl` (in `effect_control.rs`
tests) and `no method named check_param` (in `clap_params.rs`).

- [ ] **Step 3: Add the trait method with its implementations (still red on behaviour)**

`effect_control.rs`, in the trait after `set_param`:

```rust
    /// Whether [`set_param`](Self::set_param) with the same arguments would be accepted right
    /// now. It changes nothing. If it answers `Ok`, the same `set_param` succeeds as long as
    /// nothing else was queued on this control in between — the control is the only producer
    /// of its queue, so a free slot stays free. This is what lets [`SlotControls`] apply an
    /// edit to every copy or to none.
    fn check_param(&mut self, id: u32, value: f64) -> Result<(), ControlError>;
```

`clap/control.rs`: split the validation out of `set_param`:

```rust
impl ClapControl {
    /// The value `set_param` would queue for `value`: the parameter must exist, the value must
    /// be finite, and it is clamped to the range and (for a stepped parameter) rounded to a
    /// whole step. Changes nothing.
    fn prepare(&mut self, id: u32, value: f64) -> Result<f64, ControlError> {
        let known = self
            .find(id)
            .ok_or_else(|| ControlError(format!("the plugin has no parameter {id}")))?;
        if !value.is_finite() {
            return Err(ControlError(format!("{value} is not a valid value")));
        }
        let value = value.clamp(known.min, known.max);
        Ok(if known.stepped {
            value.round().clamp(known.min, known.max)
        } else {
            value
        })
    }
}
```

```rust
    fn check_param(&mut self, id: u32, value: f64) -> Result<(), ControlError> {
        self.prepare(id, value)?;
        if self.changes.slots() == 0 {
            return Err(queue_full());
        }
        Ok(())
    }

    fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
        let value = self.prepare(id, value)?;
        self.changes
            .push(ParamChange { id, value })
            .map_err(|_| queue_full())?;
        self.pending.insert(id, value);
        self.find(id)
            .ok_or_else(|| ControlError(format!("the plugin lost parameter {id}")))
    }
```
with, next to `text()` at the top of the file:

```rust
fn queue_full() -> ControlError {
    ControlError("too many parameter changes are waiting; try again".into())
}
```

`clap/placeholder.rs` (a missing plugin refuses exactly like its `set_param`):

```rust
    fn check_param(&mut self, _id: u32, _value: f64) -> Result<(), ControlError> {
        Err(ControlError(format!(
            "{} is unavailable: {}",
            self.plugin.0, self.reason
        )))
    }
```

`chain.rs` `NoControl` and `engine.rs` `FakeControl` (both are test doubles):
`fn check_param(&mut self, _id: u32, _value: f64) -> Result<(), crate::effect_control::ControlError> { Ok(()) }`
(`NoControl`: `Err(… "no params")`, matching its `set_param`; `FakeControl`: `Ok(())`).

Run: `cargo test -p infamous-adapter-engine`
Expected now: compiles; `a_later_copy_that_cannot_take_the_change_stops_it_before_any_copy_moves` FAILS with
`the first copy moved although the second could not follow` (`left: 1, right: 0`);
`check_param_fails_on_a_full_queue_without_changing_anything` PASSES (it only needs the ClapControl half).

- [ ] **Step 4: Make `SlotControls::set_param` all-or-none**

Replace the body in `effect_control.rs` (and its doc comment):

```rust
    /// Applies the change to every copy and returns the first copy's view — to all of them or
    /// to none.
    ///
    /// Every copy is asked first ([`EffectControl::check_param`]): an unknown id, a non-finite
    /// value, a placeholder or a full change queue on *any* copy rejects the change before
    /// any copy moves. The error names the copy when it is not the first. Only when all copies
    /// agreed is the change applied; that cannot fail for a reason the check could see, so the
    /// copies never diverge. (The last branch is defensive: it reports a violated invariant
    /// rather than hiding it.)
    pub fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
        if self.copies.is_empty() {
            return Err(ControlError("the slot has no running effect".to_owned()));
        }
        let total = self.copies.len();
        for (index, copy) in self.copies.iter_mut().enumerate() {
            copy.check_param(id, value).map_err(|error| {
                if index == 0 {
                    error
                } else {
                    ControlError(format!(
                        "copy {index} of {total} cannot take the change: {error}; nothing was changed"
                    ))
                }
            })?;
        }
        let result = self.copies[0].set_param(id, value)?;
        for (index, copy) in self.copies.iter_mut().enumerate().skip(1) {
            if let Err(error) = copy.set_param(id, value) {
                return Err(ControlError(format!(
                    "copy {index} of {total} rejected a change its check had accepted: {error}"
                )));
            }
        }
        Ok(result)
    }
```

- [ ] **Step 5: Run to verify everything passes**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS — including `a_rejected_change_does_not_leave_the_copies_diverged` (primary rejects at the
check, so the second copy is never touched) and `the_sink_groups_copies_of_one_slot_and_edits_reach_every_copy`.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/engine
git commit -m "fix(engine): apply a parameter edit to every plugin copy or to none"
```
