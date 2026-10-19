# Task 2 — Dependency policy: allow Boost-1.0, acknowledge five unmaintained crates

> This is Task 2 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 2: Dependency policy: allow Boost-1.0, acknowledge five unmaintained crates

**Files:**
- Modify: `deny.toml`, `Cargo.toml` (workspace dependency pins only)

**Interfaces:**
- Consumes: spec decision **U1** (allow `BSL-1.0`; ignore the `unmaintained` advisories, which are
  warnings about maintenance, not vulnerabilities). U1 originally covered two —
  `RUSTSEC-2025-0057` (`fxhash`) and `RUSTSEC-2026-0192` (`ttf-parser`). Task 0's probe
  ([`API-NOTES.md`](API-NOTES.md), "Deviations") then found three more of the same class, all via
  the `winit`/`accesskit` Wayland chain (apps and the gallery only, never the headless core), and the
  human folded them into U1 on 2026-10-18: `RUSTSEC-2026-0370` (`zvariant`),
  `RUSTSEC-2026-0371` (`zbus_names`), `RUSTSEC-2026-0372` (`zvariant_derive`). **Stop and ask the
  human** if the probe finds any advisory beyond these five: changing the advisory policy is
  security-sensitive, and the plan cannot proceed without a Boost-licensed crate (`xxhash-rust` via
  Vizia) or without `fxhash`.
- Produces: `deny.toml` allowing `BSL-1.0` and ignoring the five advisories with a written reason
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

Expected: `error[rejected]: failed to satisfy license requirements` naming `BSL-1.0`, and five
`error[unmaintained]` entries with the ids above (the two from the original U1 plus the three
Task 0 found; `RUSTSEC-2026-0192` is reached only once the probe has the winit backend).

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
# Unmaintained-crate notices are not vulnerabilities. All five are accepted for the UI stack
# (spec U1, extended 2026-10-18 after Task 0's probe); review them when Vizia, winit or accesskit
# move to maintained replacements (rustc-hash for fxhash, skrifa for ttf-parser, zbus >= 6.0
# absorbing zvariant).
ignore = [
    { id = "RUSTSEC-2025-0057", reason = "fxhash is unmaintained (no vulnerability); a hard dependency of vizia_core and vizia_style" },
    { id = "RUSTSEC-2026-0192", reason = "ttf-parser is unmaintained (no vulnerability); reached only through winit's window decorations in apps (sctk-adwaita), never through the headless core" },
    { id = "RUSTSEC-2026-0370", reason = "zvariant is unmaintained (no vulnerability); reached only through accesskit's Linux accessibility (AT-SPI) support (accesskit_unix -> zbus -> zvariant) in apps and the gallery, never through the headless core" },
    { id = "RUSTSEC-2026-0371", reason = "zbus_names is unmaintained (no vulnerability); same accesskit AT-SPI chain as RUSTSEC-2026-0370" },
    { id = "RUSTSEC-2026-0372", reason = "zvariant_derive is unmaintained (no vulnerability); same accesskit AT-SPI chain as RUSTSEC-2026-0370" },
]
```

- [ ] **Step 3: Pin the workspace dependencies**

In the root `Cargo.toml`, `[workspace.dependencies]`, add (alphabetical order is not enforced; put
the path entry with the other `infamous-*` entries):

```toml
infamous-ui-kit = { path = "crates/ui-kit" }
vizia_core = { version = "=0.4.0", default-features = false }
```

The `=` pin is deliberate (decision U5). `default-features = false` records the intent that no
optional feature is enabled by accident; note that `vizia_core` 0.4.0 declares **no** `default`
feature, so the actual licence protection is U6: nobody may enable `clipboard` (Boost) or
`markdown` (`Unicode-DFS-2016`) — those are opt-in features switched on only via the `vizia`
umbrella crate, which the gallery uses with an explicit `--no-default-features`-style feature list.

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
git commit -m "chore(deps): allow BSL-1.0, ack five unmaintained advisories and pin vizia_core for ui-kit"
```

**Expected output:** `rs-check` green; one commit.
