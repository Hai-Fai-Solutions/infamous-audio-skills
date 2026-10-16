# Task 2 — Allow Boost-1.0 in the licence policy

> This is Task 2 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 2: Allow Boost-1.0 in the licence policy

**Files:**
- Modify: `deny.toml`, `Cargo.toml` (workspace dependency pins only)

**Interfaces:**
- Consumes: spec decision **U1** (allow `BSL-1.0`). **Stop and ask the human** if the person has
  answered U1 with "no": the plan cannot proceed without a Boost-licensed crate (`xxhash-rust`
  via Vizia).
- Produces: `deny.toml` allowing `BSL-1.0`; workspace dependency entries
  `vizia_core = { version = "=0.4.0", default-features = false }` and
  `infamous-ui-kit = { path = "crates/ui-kit" }`, so Task 3 can use `workspace = true`.

The licence change comes before the crate on purpose: `cargo deny check` runs inside
`mise run rs-check` and in CI, and it must be green at every commit.

- [ ] **Step 1: Prove the failure**

Pretend the dependency exists, in a scratch copy only:

```bash
cd "${TMPDIR:-/tmp}/ui-kit-probe"       # the probe crate from Task 0
cp <repo>/deny.toml . && cargo deny check licenses 2>&1 | grep -E "^error|BSL"
```

Expected: `error[rejected]: failed to satisfy license requirements` naming `BSL-1.0`.

- [ ] **Step 2: Allow `BSL-1.0`**

In `deny.toml`, in `[licenses] allow`, add after the `MPL-2.0` entry and its comment:

```toml
    # Boost Software License 1.0: permissive, OSI approved, no copyleft. Needed by xxhash-rust (via vizia_core).
    "BSL-1.0",
```

- [ ] **Step 3: Pin the workspace dependencies**

In the root `Cargo.toml`, `[workspace.dependencies]`, add (alphabetical order is not enforced; put
the path entry with the other `infamous-*` entries):

```toml
infamous-ui-kit = { path = "crates/ui-kit" }
vizia_core = { version = "=0.4.0", default-features = false }
```

The `=` pin is deliberate (decision U5). `default-features = false` drops `clipboard`
(Boost) and `markdown` (`Unicode-DFS-2016`), which the library does not need.

- [ ] **Step 4: Verify**

```bash
cargo deny check 2>&1 | tail -5       # expect: advisories ok, bans ok, licenses ok, sources ok
```

`license-not-encountered` warnings for `BSL-1.0` are expected until Task 3 adds the dependency and
are not errors. If `advisories` reports anything for a crate in Vizia's tree later (Task 3), that
is a security-sensitive finding: stop and ask.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add deny.toml Cargo.toml
git commit -m "chore(deps): allow BSL-1.0 and pin vizia_core for the ui-kit crate"
```

**Expected output:** `rs-check` green; one commit.
