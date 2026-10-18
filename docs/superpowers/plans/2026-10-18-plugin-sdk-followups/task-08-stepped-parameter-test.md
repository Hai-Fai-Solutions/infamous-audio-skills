# Task 8 — M9: pin the stepped-parameter rounding with a test

> Task 8 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 (V3 answers what the fixture reports) · **Can run in parallel with:** everything in Phases A–C · **Shared files (append conflicts possible):** `crates/adapters/engine/tests/clap_params.rs`
> **Gates sub-project 4:** no

**The gap (review M9, from the first review's G2).** `ClapControl::set_param` rounds a value to a whole step
when the plugin marks the parameter stepped (`clap/control.rs`: `if known.stepped { value.round().clamp(min, max) }`),
but no test sets a stepped parameter. The compressor has none; the test fixture has two integer parameters
(`Latency` 0..=4096, `Emit` 0..=8192) which `nice-plug` reports as stepped. The test asked for in G2 was
`a_stepped_parameter_reports_the_plugins_own_value`.

This is a **characterization task**: the behaviour exists, so the new test is green on arrival. Its proof of
value is a mutation check (Step 4) instead of a red run — shared constraint "Tests" says characterization
tasks do it that way.

**Step 1 is an inventory step.** `api-inventory.md` V3 records what the fixture reports for `Latency`: on
the plan's second pass it was `stepped: true, min: 0.0, max: 4096.0` in plain integer units (Task 0 re-checks). The test below is written so it holds for plain integer units
(`min = 0, max = 4096`) and for a normalised stepped range (`0..=1`); if V3 shows anything else (for example
a non-zero `min` with fractional steps) adjust `base` and say so in the ledger.

**Files:**
- Modify: `crates/adapters/engine/tests/clap_params.rs` (import `FIXTURE_ID`; `create` → `create_of`; one new test)

**Interfaces:**
- Consumes: `support::FIXTURE_ID`, `EffectControl::{params, set_param}`, `EffectParam { id, min, max, value, stepped, .. }`.
- Produces: `fn create_of(plugin: &str) -> CreatedEffect` (test helper; `create()` stays as `create_of(COMPRESSOR_ID)`).

- [ ] **Step 1: Read V3 and the code under test**

Read `api-inventory.md` section 3, row V3. Read `crates/adapters/engine/src/clap/control.rs`
`ClapControl::set_param` (the `known.stepped` branch).

- [ ] **Step 2: Write the test**

In `tests/clap_params.rs` change the import to
`use support::{COMPRESSOR_ID, FIXTURE_ID, PathLocator, drive_until_sound, engine, graph, mono_stem, plugin_slot};`
and turn `create()` into

```rust
fn create_of(plugin: &str) -> CreatedEffect {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(plugin.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state: None,
    };
    resolver
        .create(&CreateRequest {
            slot: &slot,
            rate: RATE,
            channels: 1,
        })
        .unwrap()
}

fn create() -> CreatedEffect {
    create_of(COMPRESSOR_ID)
}
```

Add the test:

```rust
/// Review finding M9: a stepped parameter takes whole steps only. A value between two steps is
/// rounded to the nearer one (so `.6` goes up and `.4` goes down — floor or ceil alone would
/// fail one of them), a value past the end is clamped first, and the control reports the
/// value it will really apply, not the one it was given.
#[test]
fn a_stepped_parameter_rounds_to_a_whole_step_and_reports_the_plugins_own_value() {
    let mut control = create_of(FIXTURE_ID).control.unwrap();
    let latency = named(control.as_mut(), "Latency");
    assert!(
        latency.stepped,
        "the fixture's integer parameter must be reported as stepped: {latency:?}"
    );
    // A step in the middle of the range, whatever the units.
    let base = (latency.min + ((latency.max - latency.min) / 2.0).floor()).floor();

    let up = control.set_param(latency.id, base + 0.6).unwrap();
    assert_eq!(up.value, base + 1.0, "0.6 of a step must round up: {up:?}");
    let down = control.set_param(latency.id, base + 0.4).unwrap();
    assert_eq!(down.value, base, "0.4 of a step must round down: {down:?}");

    let top = control.set_param(latency.id, latency.max + 10.0).unwrap();
    assert_eq!(top.value, latency.max, "past the end clamps to the last step");
    assert_eq!(top.value.fract(), 0.0);

    // What the control reports and what a fresh listing reports agree.
    assert_eq!(named(control.as_mut(), "Latency").value, latency.max);

    // A continuous parameter of the same plugin is not rounded.
    let gain = named(control.as_mut(), "Gain");
    assert!(!gain.stepped);
    let target = gain.min + (gain.max - gain.min) * 0.123_456;
    let set = control.set_param(gain.id, target).unwrap();
    assert!((set.value - target).abs() < 1e-9, "{set:?} vs {target}");
}
```

- [ ] **Step 3: Run it (green on arrival)**

Run: `cargo test -p infamous-adapter-engine --test clap_params a_stepped_parameter`
Expected: PASS. If it fails, read the failure: either V3 differs from the assumption (adjust the test, Step 1)
or `set_param` really mishandles stepped values (a genuine bug — fix `control.rs` in this commit and say so in
the ledger).

- [ ] **Step 4: Mutation check**

Temporarily change `clap/control.rs` `set_param` so the stepped branch does not round
(`value.round().clamp(known.min, known.max)` → `value`), run the test, expect FAIL
(`0.6 of a step must round up`), then restore the file:

```bash
git checkout crates/adapters/engine/src/clap/control.rs
```

Run the test once more: PASS. Say in the commit body that the mutation check was done.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/engine/tests/clap_params.rs
git commit -m "test(engine): pin the rounding of stepped plugin parameters"
```
