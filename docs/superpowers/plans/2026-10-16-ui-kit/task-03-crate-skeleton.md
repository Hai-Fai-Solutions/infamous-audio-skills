# Task 3 — The `ui-kit` crate skeleton and the headless guard

> This is Task 3 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 3: The `ui-kit` crate skeleton and the headless guard

**Files:**
- Create: `crates/ui-kit/Cargo.toml`, `crates/ui-kit/src/lib.rs`
- Modify: `Cargo.toml` (workspace members), `mise.toml`

**Interfaces:**
- Consumes: workspace dependency entries from Task 2.
- Produces: package `infamous-ui-kit` at `crates/ui-kit` with features `default = ["gui"]` and
  `gui = ["dep:vizia_core"]`; a `lib.rs` with the crate docs and an (initially empty) `gui` module
  gate; the mise task `ui-kit-headless`.

- [ ] **Step 1: Write the failing guard first**

Add to `mise.toml` (after `rs-bench`):

```toml
[tasks.ui-kit-headless]
description = "ui-kit's headless core builds and tests without Vizia or Skia"
run = [
    "cargo test -p infamous-ui-kit --no-default-features",
    "sh -c 'out=$(cargo tree -p infamous-ui-kit --no-default-features -e normal,dev,build) || exit 1; if printf \"%s\\n\" \"$out\" | grep -i -E \"vizia|skia\"; then echo \"ui-kit-headless: Vizia/Skia leaked into the headless tree\" >&2; exit 1; fi'",
]
```

Run: `mise run ui-kit-headless`
Expected: FAIL: `cannot specify features for packages outside of workspace` (cargo 1.99 rejects the
`--no-default-features` flag for a package spec outside the workspace before resolving it; a plain
`cargo build -p infamous-ui-kit` without feature flags reports
`package ID specification 'infamous-ui-kit' did not match any packages`).

- [ ] **Step 2: Create the crate**

`crates/ui-kit/Cargo.toml`:

```toml
[package]
name = "infamous-ui-kit"
description = "Reusable Vizia components, themes and parameter binding for the app and the plugin editors."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[features]
# `gui` holds the Vizia views. Without it the crate is a headless core that builds in seconds.
default = ["gui"]
gui = ["dep:vizia_core"]

[dependencies]
thiserror.workspace = true
vizia_core = { workspace = true, optional = true }

[lints]
workspace = true
```

`crates/ui-kit/src/lib.rs`:

```rust
//! Reusable Vizia components for the app and the plugin editors.
//!
//! The crate has a headless core (no Vizia, testable without a window) and, behind the `gui`
//! feature, the views built on it. It knows nothing about the application, the engine or CLAP:
//! hosts implement `binding::ParamBinding` and the widgets drive it.
```

In the root `Cargo.toml`, add `"crates/ui-kit",` to `members` after `"crates/mir",`.

- [ ] **Step 3: Run the guard**

Run: `mise run ui-kit-headless`
Expected: `cargo test` reports `running 0 tests` and passes; the `cargo tree` grep prints nothing
and the task exits 0 (the `!` inverts grep's "no match" status).

Then prove the guard bites. Temporarily make `vizia_core` a non-optional dependency under
`[dependencies]` (`vizia_core.workspace = true`, dropping `optional = true` — and `gui` must
temporarily stop using `dep:vizia_core`, e.g. `gui = []`, because cargo rejects `dep:` for a
non-optional dependency), run `mise run ui-kit-headless`, expect FAIL (command 1 passes, then the
tree grep prints `vizia_core`/`skia` and the task exits 1), and revert the manifest to its
committed form.

- [ ] **Step 4: Full gate**

```bash
cargo fmt --all
cargo build -p infamous-ui-kit                    # default features: downloads Skia, takes minutes the first time
mise run rs-check
cargo xtask arch-check                           # includes infamous-ui-kit as Layer::UiKit with no path dependencies
```

Expected: all green. `cargo deny check` now sees `vizia_core`'s tree: only `BSL-1.0` was a
problem and Task 2 allowed it. Advisory findings are a stop-and-ask condition.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock mise.toml crates/ui-kit
git commit -m "feat(ui-kit): add the crate skeleton with a headless feature split"
```

**Expected output:** `rs-check` green; `mise run ui-kit-headless` green; one commit.
