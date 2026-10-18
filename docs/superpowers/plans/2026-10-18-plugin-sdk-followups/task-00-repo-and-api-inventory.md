# Task 0 — Verify the repo and resolve the open API questions

> Task 0 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> This task produces no Rust code in the workspace.
>
> **Depends on:** nothing · **Can run in parallel with:** none · **Shared files (append conflicts possible):** none
> **Gates sub-project 4:** no (but every other task needs its answers)

The plan was written by reading the code at `8e67782`; most of its code was later compiled on a scratch copy
(README, "Provenance"). Task 0 proves the starting point is sound on *your* branch and answers the questions
in [`api-inventory.md`](api-inventory.md) section 2 that are still open (V7, V10; V3 and V6 only to confirm).

**Files:**
- Modify: `docs/superpowers/plans/2026-10-18-plugin-sdk-followups/api-inventory.md` (section 3)
- Modify: any `task-*.md` whose assumption turns out false

**Interfaces:**
- Consumes: nothing.
- Produces: section 3 of `api-inventory.md` (answers V1–V10).

- [ ] **Step 1: Branch and baseline**

```bash
git status --short            # clean, or only this plan folder (untracked): commit it first, see below
git merge-base --is-ancestor 8e67782 HEAD && echo "has the compressor knee docs"
git switch -c fix/plugin-sdk-followups               # from the branch that contains 8e67782
git add docs/superpowers/plans/2026-10-18-plugin-sdk-followups   # if the plan folder is untracked
git commit -m "docs(plugins): plan the plugin SDK review follow-ups"
mise run rs-check 2>&1 | tail -5                     # V10: must be green before anything else
```

If `8e67782` is not an ancestor, STOP: the dB-knee branch has to be merged (or this branch cut from it)
first. If `rs-check` is red, STOP and report the first failure; the plan assumes a green baseline.

- [ ] **Step 2: V1 — `File::lock` exists and conflicts between two opens of one file**

Write `lock_probe.rs` in the scratchpad directory (not the repo):

```rust
use std::fs::{File, OpenOptions, TryLockError};

fn main() {
    let path = std::env::temp_dir().join("infamous-lock-probe");
    let a = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).unwrap();
    a.lock().unwrap();
    let b = OpenOptions::new().read(true).write(true).open(&path).unwrap();
    match b.try_lock() {
        Err(TryLockError::WouldBlock) => println!("second open: WouldBlock (conflicts, as the plan assumes)"),
        Ok(()) => println!("second open: LOCKED (plan assumption V1 is FALSE)"),
        Err(TryLockError::Error(e)) => println!("second open: error {e}"),
    }
    drop(a);
    assert!(b.try_lock().is_ok(), "released when the first handle closes");
    let _: File = b;
}
```

Run: `rustc --edition 2024 -o lock_probe lock_probe.rs && ./lock_probe` (from the scratchpad). Expected:
`WouldBlock`. If it does not compile, record the stable names that do (`File::lock`, `lock_shared`,
`try_lock`, `unlock`) and adapt Task 2; if the second open locks, Task 2's design does not work and you
STOP.

- [ ] **Step 3: V2, V4, V5 — read the dependency sources**

```bash
set D (ls -d ~/.cargo/registry/src/*/ | head -1)   # fish: the registry checkout directory
grep -n "pub fn slots" $D/rtrb-0.3.5/src/lib.rs
grep -n "pub fn waitid\|pub enum WaitId\|pub struct WaitIdOptions\|const EXITED\|const NOHANG\|const NOWAIT" $D/rustix-1.1.5/src/process/wait.rs
grep -rn "request_flush" $D/nice-plug-0.4.2/src
```

(Use the versions in `Cargo.lock`: `grep -A1 'name = "rustix"' Cargo.lock`. The second pass of this plan
already read these files; the answers are in `api-inventory.md` section 3. Re-check them here only to
confirm nothing moved.)

Record: whether `Producer::slots()` is the *free* slot count; the exact `rustix::process` names and
whether the `process` feature (already enabled in the workspace) exposes them; whether nice-plug can
trigger `request_flush` at all.

- [ ] **Step 4: V3 — what the fixture reports for `Latency`**

Add this temporary test to `crates/adapters/engine/tests/clap_params.rs` (do not commit it):

```rust
#[test]
fn probe_fixture_params() {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(support::FIXTURE_ID.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state: None,
    };
    let created = resolver
        .create(&CreateRequest { slot: &slot, rate: RATE, channels: 1 })
        .unwrap();
    for p in created.control.unwrap().params() {
        println!("{:?}", p);
    }
}
```

Run `cargo test -p infamous-adapter-engine --test clap_params probe_fixture_params -- --nocapture`.
Record the `Latency` line (`stepped`, `min`, `max`, `value`). Then delete the probe (`git checkout
crates/adapters/engine/tests/clap_params.rs`).

- [ ] **Step 5: V7 — the helper and the CLI land together**

```bash
cargo build --quiet -p infamous-cli
ls target/debug/infamous-plugin-scan 2>&1   # may exist from earlier test runs; a fresh checkout has none (M8)
cargo build --quiet --profile dev -p infamous-adapter-engine -p infamous-cli --bin infamous-plugin-scan --bin infamous-audio
ls target/debug/infamous-audio target/debug/infamous-plugin-scan   # expected: both present
```

Record whether cargo accepts the `-p … -p … --bin … --bin …` form (Task 11 builds on it).

- [ ] **Step 6: Write section 3 of `api-inventory.md`**

One line per V-row: `V<n>: <answer> — <evidence>`. For every answer that differs from the table's
assumption, edit the dependent task files now and list the edits under a heading "Plan corrections made".

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add docs/superpowers/plans/2026-10-18-plugin-sdk-followups
git commit -m "docs(plugins): record the verified APIs for the plugin SDK follow-ups"
```

Expected: `rs-check` green (no Rust file changed).
