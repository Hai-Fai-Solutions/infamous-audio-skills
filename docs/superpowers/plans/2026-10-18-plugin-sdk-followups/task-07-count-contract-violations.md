# Task 7 — M2: release builds count block-contract violations instead of ignoring them

> Task 7 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 (Task 5 makes the count visible in health; Task 7 works without it) · **Can run in parallel with:** 1, 2, 3, 4, 5, 6 (same file as 6, different function) · **Shared files (append conflicts possible):** `crates/adapters/engine/src/clap/effect.rs` (Task 6)
> **Gates sub-project 4:** no

**The gap (review M2).** `ClapEffect::process` guards its fixed buffers with two debug assertions, then in release
builds returns early, silently, when the engine hands it a block above `MAX_FRAMES` (4096) or a channel count it
was not built for:

```rust
if frames == 0 || frames > MAX_FRAMES { return; }          // effect.rs ~203
if channels.len() != self.channels { return; }              // effect.rs ~218
```

The input passes through (the buffer is untouched), which is the right *audio* behaviour, but nothing counts it.
A real bug in the engine's block splitting would make a plugin quietly stop working in release builds only.

**The fix.** A pure `block_violation(frames, channels, expected) -> Option<BlockViolation>`; `process` keeps the
debug assertions (same messages, so the existing `should_panic` tests stay valid) and in release adds one to the
same `flags.failures` counter a failing plugin uses. That counter already reaches `ControlEvent::ProcessFailed`,
`EngineEvent::PluginProcessFailures` and (Task 5) `EngineHealth.plugin_failures`. An empty block (`frames == 0`)
is not a violation and stays a silent no-op.

**Test strategy.** `debug_assert!` makes the release behaviour unobservable in a normal `cargo test`, so:
the decision is a pure function with an always-on unit test; the integration tests split by profile — the
existing `#[should_panic]` tests run only with `debug_assertions`, new twins assert the counted pass-through
only without them (`cargo test --release`). The release twins are not part of `mise run rs-check`; Step 4
runs them by hand and the README lists wiring them into CI as an open question.

**Files:**
- Modify: `crates/adapters/engine/src/clap/effect.rs:~196-230` (`BlockViolation`, `block_violation`, `process`)
- Modify: `crates/adapters/engine/tests/clap_effect.rs:~159-180` (gate two tests, add two)
- Test: `effect.rs` `mod tests`, `tests/clap_effect.rs`

**Interfaces:**
- Consumes: `MAX_FRAMES`, `Flags.failures`.
- Produces: private `enum BlockViolation { TooManyFrames, ChannelMismatch }` (`Display`), private `fn block_violation(frames: usize, channels: usize, expected: usize) -> Option<BlockViolation>`.

- [ ] **Step 1: Write the failing tests**

In `effect.rs` `mod tests`:

```rust
    /// The block contract as data: what the debug assertion rejects and what release counts.
    #[test]
    fn the_block_contract_names_both_violations() {
        assert_eq!(block_violation(128, 2, 2), None);
        assert_eq!(block_violation(MAX_FRAMES, 1, 1), None, "the limit itself is allowed");
        assert_eq!(
            block_violation(MAX_FRAMES + 1, 2, 2),
            Some(BlockViolation::TooManyFrames)
        );
        assert_eq!(
            block_violation(128, 1, 2),
            Some(BlockViolation::ChannelMismatch)
        );
        assert!(BlockViolation::TooManyFrames
            .to_string()
            .contains("the engine must never hand a hosted plugin more than"));
        assert!(BlockViolation::ChannelMismatch
            .to_string()
            .contains("a hosted plugin is built for a fixed channel layout"));
    }
```

In `tests/clap_effect.rs`: add `#[cfg(debug_assertions)]` above the two existing `#[test]` +
`#[should_panic…]` pairs (`a_block_larger_than_the_plugin_limit_is_a_bug_not_a_truncation`,
`a_channel_count_the_plugin_was_not_built_for_is_a_bug_not_a_no_op`) and append the release twins in a
module of their own — their imports are unused in a debug build, and `clippy -D warnings` would reject
them at the top of the file:

```rust
/// Release builds (`cargo test --release`): the same two violations are not silent any more.
/// The block passes through untouched and each violation is counted for `poll` to report (M2).
#[cfg(not(debug_assertions))]
mod release_contract {
    use infamous_adapter_engine::{ControlEvent, CreatedEffect, EffectResolver};

    use super::{COMPRESSOR_ID, request, resolver, slot};

    #[test]
    fn a_block_larger_than_the_plugin_limit_is_counted_and_passed_through_in_release() {
        let slot = slot(COMPRESSOR_ID);
        let CreatedEffect {
            mut effect,
            control,
        } = resolver().create(&request(&slot, 2)).unwrap();
        let mut control = control.unwrap();
        let (mut l, mut r) = (vec![0.25_f32; 4_097], vec![-0.25_f32; 4_097]);
        effect.process(&mut [&mut l, &mut r]);
        assert!(l.iter().all(|v| *v == 0.25) && r.iter().all(|v| *v == -0.25));
        assert!(
            control.poll().contains(&ControlEvent::ProcessFailed { count: 1 }),
            "the violation was ignored"
        );
    }

    #[test]
    fn a_channel_count_the_plugin_was_not_built_for_is_counted_in_release() {
        let slot = slot(COMPRESSOR_ID);
        let CreatedEffect {
            mut effect,
            control,
        } = resolver().create(&request(&slot, 1)).unwrap();
        let mut control = control.unwrap();
        let (mut l, mut r) = (vec![0.25_f32; 8], vec![0.25_f32; 8]);
        effect.process(&mut [&mut l, &mut r]);
        assert!(l.iter().all(|v| *v == 0.25));
        assert!(
            control.poll().contains(&ControlEvent::ProcessFailed { count: 1 }),
            "the violation was ignored"
        );
    }
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-engine --lib the_block_contract_names_both_violations`
Expected: FAIL to compile (`cannot find function block_violation`).

Run (after Step 3's first block only, i.e. with the helper but the old `process`):
`cargo test --release -p infamous-adapter-engine --test clap_effect counted`
Expected: FAIL with `the violation was ignored`. (The release build takes a few minutes the first time.)

- [ ] **Step 3: Implement**

In `effect.rs` (add `use std::fmt;` at the top) above `impl AudioEffect for ClapEffect`:

```rust
/// How a block can break the contract between the engine and a hosted plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockViolation {
    /// More frames than the buffers prepared in [`ClapEffect::new`].
    TooManyFrames,
    /// A channel count the plugin instance was not built for.
    ChannelMismatch,
}

impl fmt::Display for BlockViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyFrames => write!(
                f,
                "the engine must never hand a hosted plugin more than {MAX_FRAMES} frames"
            ),
            Self::ChannelMismatch => {
                write!(f, "a hosted plugin is built for a fixed channel layout")
            }
        }
    }
}

/// What is wrong with a block of `frames` frames and `channels` channels for an instance built
/// for `expected` channels, if anything. An empty block is fine (the caller skips it).
fn block_violation(frames: usize, channels: usize, expected: usize) -> Option<BlockViolation> {
    if frames > MAX_FRAMES {
        Some(BlockViolation::TooManyFrames)
    } else if channels != expected {
        Some(BlockViolation::ChannelMismatch)
    } else {
        None
    }
}
```

and replace the head of `process` (everything before `for (copy, channel) in self.input…`):

```rust
    fn process(&mut self, channels: &mut [&mut [f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        if frames == 0 {
            return;
        }
        let violation = block_violation(frames, channels.len(), self.channels);
        // Debug builds stop where the bug can be seen. Release builds pass the block through
        // untouched (never a truncated block) and count the violation, so a splitting bug in the
        // engine is reported as a plugin failure instead of a plugin that quietly stopped (M2).
        debug_assert!(
            violation.is_none(),
            "{}",
            violation.map_or_else(String::new, |v| v.to_string())
        );
        if violation.is_some() {
            self.flags.failures.fetch_add(1, Ordering::Relaxed);
            return;
        }
```

- [ ] **Step 4: Run to verify they pass**

```bash
cargo test -p infamous-adapter-engine                              # debug: should_panic tests + unit test
cargo test --release -p infamous-adapter-engine --test clap_effect # release twins
```
Expected: both PASS (the `should_panic` pair compiles out in release, the twins compile out in debug).

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/engine
git commit -m "fix(engine): count block-contract violations instead of ignoring them in release"
```
