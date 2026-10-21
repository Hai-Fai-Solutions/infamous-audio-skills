# Task 1 — Dependency policy and workspace dependencies

> Task 1 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** 2, 16 · **Shared files (append conflicts possible):** root Cargo.toml

New dependencies come first and alone, so every later task compiles against a licence-checked
workspace. This task adds **workspace dependency entries only** (no crate uses them yet) and proves
each one passes `cargo deny`.

**Files:**
- Modify: `Cargo.toml` (`[workspace.dependencies]`), `deny.toml` (only if a licence needs allowing),
  `Cargo.lock`
- Create (temporary, deleted in Step 5): `/tmp/dep-probe/` outside the workspace

**Interfaces:**
- Consumes: the existing `[workspace.dependencies]` table.
- Produces: workspace dependency names used by later tasks: `toml`, `rfd`, `rmcp`, `tokio`; `dirs-next` is **not** added (paths are computed from environment values
  like `apps/cli` does).

- [ ] **Step 1: Probe each candidate in a scratch crate**

```bash
mkdir -p /tmp/dep-probe && cd /tmp/dep-probe && cargo init --lib --name probe >/dev/null
# `cargo add` applies one --features set to every package it adds, so the four candidates are
# added one at a time, each with its own feature set.
cargo add toml@0.9 2>&1 | tail -5
cargo add rfd@0.15 --no-default-features --features xdg-portal,async-std 2>&1 | tail -5
cargo add tokio --no-default-features --features rt,macros,io-std,sync 2>&1 | tail -5
cargo add rmcp --no-default-features --features server,transport-io 2>&1 | tail -5
cargo tree -e normal --prefix none | sort -u | wc -l
```

The scratch crate needs `license = "MIT"` in its `Cargo.toml`: cargo-deny's privacy test exempts
only crates with `publish = false`, and `cargo init` leaves `publish` unset, so the probe counts
as publishable and is licence-checked — without a licence expression the probe itself fails.

Use the newest compatible versions; record the exact versions. `rmcp` was 3.5.x when this plan was written (spec S15): check its licence in the repository's
`LICENSE` file (the docs page does not state it) and that `--no-default-features --features
server,transport-io` builds without the `#[tool]` macro crates; keep `macros` off unless Task 24 needs it. For `rfd` use the `xdg-portal` + `tokio`-free configuration on Linux:
`default-features = false, features = ["xdg-portal", "async-std"]` — verify which feature set builds
**without GTK**; if only GTK builds, record that and use the portal feature anyway (spec S18).

- [ ] **Step 2: Run `cargo deny` against the probe's tree**

Copy `deny.toml` next to the probe and run `cargo deny check licenses bans advisories`. Expected: a
list of licences. Any licence not in `deny.toml`'s allow list is a decision: allowed ones are MIT,
Apache-2.0, BSD-*, ISC, Zlib, CC0, Unicode-*, MPL-2.0 (unmodified). **Anything else (GPL, AGPL,
SSPL, BUSL) → STOP and report** — for `rfd` the fallback is `native-dialog`; for `rmcp` the fallback is
a hand-written JSON-RPC loop (Task 24 explains the seam). Also record `cargo tree -e normal --prefix
none | sort -u | wc -l` for the probe crate in `api-inventory.md`; a surprising count is worth a
sentence.

- [ ] **Step 3: Add the entries to the workspace**

In `[workspace.dependencies]` of the root `Cargo.toml`, alphabetically among the other entries
(`rfd`, `rmcp`, `tokio`, `toml` — the four are in alphabetical order too):

```toml
rfd = { version = "0.15", default-features = false, features = ["xdg-portal", "async-std"] }
rmcp = { version = "3.6", default-features = false, features = ["server", "transport-io"] }
tokio = { version = "1", default-features = false, features = ["rt", "macros", "io-std", "sync"] }
toml = "0.9"
```

(replace with the versions and features from Step 1; keep `default-features = false`).

- [ ] **Step 4: Verify**

```bash
cargo metadata --format-version 1 >/dev/null
cargo deny check
mise run rs-check
```

Expected: all green. `rs-check` compiles nothing new (unused workspace deps are legal).

- [ ] **Step 5: Clean up and commit**

```bash
rm -rf /tmp/dep-probe
git add Cargo.toml Cargo.lock deny.toml \
  docs/superpowers/plans/2026-10-18-app-shell/task-01-dependencies-and-skeletons.md \
  docs/superpowers/plans/2026-10-18-app-shell/api-inventory.md
git commit -m "build(app-shell): add toml, rfd, rmcp and tokio to the workspace dependencies"
```
