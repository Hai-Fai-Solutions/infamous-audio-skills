# Task 2 — Dependency policy: allow Boost-1.0, acknowledge two unmaintained crates

> This is Task 2 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 2: Dependency policy: allow Boost-1.0, acknowledge two unmaintained crates

**Files:**
- Modify: `deny.toml`, `Cargo.toml` (workspace dependency pins only)

**Interfaces:**
- Consumes: spec decision **U1** (allow `BSL-1.0`; ignore the two `unmaintained` advisories
  `RUSTSEC-2025-0057` and `RUSTSEC-2026-0192`, which are warnings about maintenance, not
  vulnerabilities). **Stop and ask the human** if U1 has not been answered "yes": changing the
  advisory policy is security-sensitive, and the plan cannot proceed without a Boost-licensed crate
  (`xxhash-rust` via Vizia) or without `fxhash`.
- Produces: `deny.toml` allowing `BSL-1.0` and ignoring the two advisories with a written reason
  each; workspace dependency entries
  `vizia_core = { version = "=0.4.0", default-features = false }` and
  `infamous-ui-kit = { path = "crates/ui-kit" }`, so Task 3 can use `workspace = true`.

The licence change comes before the crate on purpose: `cargo deny check` runs inside
`mise run rs-check` and in CI, and it must be green at every commit.

- [ ] **Step 1: Prove the failure**

Pretend the dependency exists, in a scratch copy only (the probe crate from Task 0 has `vizia`
with the winit backend):

```bash
cd "${TMPDIR:-/tmp}/ui-kit-probe"
cp <repo>/deny.toml . && cargo deny check licenses advisories 2>&1 | grep -E "^error|BSL|ID:"
```

Expected: `error[rejected]: failed to satisfy license requirements` naming `BSL-1.0`, and two
`error[unmaintained]` entries with the ids above.

- [ ] **Step 2: Allow `BSL-1.0`**

In `deny.toml`, in `[licenses] allow`, add after the `MPL-2.0` entry and its comment:

```toml
    # Boost Software License 1.0: permissive, OSI approved, no copyleft. Needed by xxhash-rust (via vizia_core).
    "BSL-1.0",
```

In the same file, replace the `[advisories]` section with:

```toml
[advisories]
yanked = "deny"
# Unmaintained-crate notices are not vulnerabilities. Both are accepted for the UI stack (spec U1);
# review them when Vizia or winit move to maintained replacements (rustc-hash, skrifa).
ignore = [
    { id = "RUSTSEC-2025-0057", reason = "fxhash is unmaintained (no vulnerability); a hard dependency of vizia_core and vizia_style" },
    { id = "RUSTSEC-2026-0192", reason = "ttf-parser is unmaintained (no vulnerability); reached only through winit's window decorations in apps (sctk-adwaita), never through the headless core" },
]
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

`license-not-encountered` and `advisory-not-detected` warnings are expected until Tasks 3 and 23 add
the dependencies and are not errors. If `advisories` reports anything else for a crate in Vizia's
tree later (Tasks 3 and 23), that is a security-sensitive finding: stop and ask.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add deny.toml Cargo.toml
git commit -m "chore(deps): allow BSL-1.0, ack two unmaintained advisories and pin vizia_core for ui-kit"
```

**Expected output:** `rs-check` green; one commit.
