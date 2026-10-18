# Task 21 — M13: the three small layering leaks — accept, document, pin with tests

> Task 21 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 3 (the locate test reads the ledger format of Task 2) · **Can run in parallel with:** nothing that edits `catalog.rs` ahead of it in the order 3 → 13 → 14 → 16 → 21 · **Shared files (append conflicts possible):** `crates/domain/src/{plugin,lib}.rs`, `crates/application/src/{engine_ports,plugin_ports}.rs` (comments only), `crates/adapters/plugins/tests/catalog.rs`
> **Gates sub-project 4:** no
>
> **Needs a decision from the user — see the README, "Decisions needing the user", item M13.** This task
> implements the *default*: accept and document. If the user chooses to fix the `locate` leak instead, do not
> start this task; the alternative is outlined at the end and becomes a separate task.

**The three leaks (review M13).**

1. **`domain::plugin` hard-codes the `clap:` prefix and has `EffectKind::clap`.** The domain "knows" a plugin
   format. *Why accept:* an `EffectKind` is a string saved verbatim in every project (`project.json`, app-shell
   Task 17); `gain`, `lowpass` and `clap:<id>` are all values of one persisted vocabulary, and a plugin slot is a
   domain concept. What must not happen is the prefix drifting between the writer and the readers (engine
   registration, tests, a future composition root). So: make the constant public, say why it lives here, and
   pin its value with a test whose message names the consequence of changing it.
2. **`application::EffectParam` is documented in CLAP terms.** Its *fields* (`id: u32`, `name`, `module` as a
   group path, `min`/`max`/`default`/`value` in the plugin's own units, `stepped`) are what every plugin API has
   (VST3, LV2, AU all have numeric ids, groups, ranges and step counts). *Why accept:* nothing in the type is
   CLAP-specific; only two doc comments say "CLAP". Reword them.
3. **`PluginLocator::locate` looks like a query but records the plugin as loaded in the crash ledger** (for a
   third-party plugin) and re-hashes the bundle under the catalog mutex on the engine-create path. *Why
   accept:* the write must happen *before* the library runs or the crash ledger (D12) is useless, and `locate`
   is the last call before the library loads. Splitting it into `locate` + `begin_load` would give the engine
   two calls to get right in the right order and would not remove the I/O. *What changes:* the trait documents
   the side effect and the cost, and a catalog test pins exactly when the ledger is written (never for
   first-party, read-only or refused plugins; once per catalog for third-party).

**Files:**
- Modify: `crates/domain/src/plugin.rs` (public `CLAP_KIND_PREFIX`, docs, test), `crates/domain/src/lib.rs` (re-export)
- Modify: `crates/application/src/engine_ports.rs:~32-45` (`EffectParam` docs), `crates/application/src/plugin_ports.rs` (`PluginLocator` docs)
- Test: `crates/adapters/plugins/tests/catalog.rs`

**Interfaces:**
- Consumes: Task 2/3 ledger format (`active`, `owners`).
- Produces: `infamous_domain::CLAP_KIND_PREFIX: &str = "clap:"`; no behaviour change.

- [ ] **Step 1: Write the tests**

`crates/domain/src/plugin.rs`, in `mod tests`:

```rust
    /// The prefix is part of the saved project format: every stored plugin slot has a kind that
    /// starts with it. Changing it would orphan them all, so this test is a tripwire, not a
    /// restatement.
    #[test]
    fn the_clap_kind_prefix_is_part_of_the_saved_project_format() {
        assert_eq!(
            CLAP_KIND_PREFIX, "clap:",
            "changing the prefix orphans every plugin slot in every saved project; write a migration first"
        );
        let kind = EffectKind::clap(&PluginId("com.example.a".into()));
        assert!(kind.0.starts_with(CLAP_KIND_PREFIX));
    }
```

`crates/adapters/plugins/tests/catalog.rs`:

```rust
fn ledger(env: &Env) -> serde_json::Value {
    serde_json::from_slice(&fs::read(env.dir.path().join("state/plugins-state.json")).unwrap())
        .unwrap()
}

/// `PluginLocator::locate` is documented as the "about to load" call. This pins what it writes:
/// the crash ledger gets a claim for a third-party plugin that is really handed out, once, and
/// nothing else ever changes it.
#[test]
fn locate_records_a_loaded_third_party_plugin_exactly_once_and_nothing_else() {
    let env = Env::new();
    let catalog = env.open(true);
    catalog.install(&id("fp")).unwrap();
    catalog.set_enabled(&id("fp"), true).unwrap();
    catalog.set_enabled(&id("tp"), true).unwrap();

    // A first-party plugin is verified, not recorded.
    catalog.locate(&id("fp")).unwrap();
    assert_eq!(ledger(&env)["active"], serde_json::json!([]));

    // A plugin that is refused leaves no trace either.
    catalog.set_enabled(&id("tp"), false).unwrap();
    assert!(catalog.locate(&id("tp")).is_err());
    assert_eq!(ledger(&env)["active"], serde_json::json!([]));
    catalog.set_enabled(&id("tp"), true).unwrap();

    // A third-party plugin that is handed out is recorded as loaded …
    catalog.locate(&id("tp")).unwrap();
    assert_eq!(ledger(&env)["active"], serde_json::json!(["tp"]));
    // ... once: asking again does not write the ledger. (Rewriting identical bytes would not show,
    // so the file is removed and must stay removed.)
    let state_file = env.dir.path().join("state/plugins-state.json");
    fs::remove_file(&state_file).unwrap();
    catalog.locate(&id("tp")).unwrap();
    assert!(!state_file.exists(), "a repeated locate rewrote the ledger");
}

/// A read-only view cannot be used as a loader at all, so it can never claim anything.
#[test]
fn a_read_only_catalog_never_records_a_loaded_plugin() {
    let env = Env::new();
    let managing = env.open(true);
    managing.set_enabled(&id("tp"), true).unwrap();
    drop(managing);
    let view =
        FolderCatalog::open_read_only_scanning(env.config(true), Box::new(env.scanner.clone()));
    assert!(matches!(
        view.locate(&id("tp")),
        Err(LocateError::NotInstalled(_))
    ));
    assert_eq!(ledger(&env)["active"], serde_json::json!([]));
}
```

Run: `cargo test -p infamous-domain -p infamous-adapter-plugins`
Expected: all three PASS on arrival — they are tripwires and characterization tests of behaviour that
exists, as the shared constraints allow for such tasks. Their proof of value is the mutation check in
Step 3, not a red run.

- [ ] **Step 2: Document**

`domain/src/plugin.rs`:

```rust
//! Identity of plugins and the saved state of an effect.
//!
//! An [`EffectKind`] is a string saved verbatim in every project. Built-in effects use plain
//! names (`gain`, `lowpass`); a plugin effect is `clap:<plugin id>`. The prefix is therefore part of
//! the stored project format — this module owns it so that the writers and readers of the format
//! (the engine's resolver registration, the project storage, the tests) share one literal. The domain
//! does not know how to host a plugin; it only knows how a plugin slot is spelled.

/// Prefix of an [`EffectKind`] that names a CLAP plugin: `clap:<plugin id>`. Frozen: changing it
/// orphans every plugin slot in every saved project.
pub const CLAP_KIND_PREFIX: &str = "clap:";
```
(delete the old private `const` and its comment; `lib.rs`: `pub use plugin::{CLAP_KIND_PREFIX, EffectState, PluginId};`.)

`engine_ports.rs`, `EffectParam`: change `/// Lowest value in the plugin's own units (CLAP `min_value`).` to
`/// Lowest value, in the plugin's own units.`, and `/// Group path such as `Filter/Envelope`; empty for top-level parameters.`
stays; add to the struct doc: "The fields are what every plugin API offers (a numeric id, a name, an optional
group path, a range, a step flag); nothing here is specific to one plugin format."

`plugin_ports.rs`:

```rust
/// Finds the file of an enabled plugin. Used by the audio engine when it creates an effect.
///
/// **This is not a pure query.** A successful `locate` is the engine's "about to load this" call,
/// and an implementation may act on that: the folder catalog re-verifies a first-party bundle's
/// hash against its manifest right before returning the path (one read and SHA-256 of the bundle,
/// on the thread that creates the effect), and records a third-party plugin as *loaded* in the
/// crash ledger (D12) — which has to happen before the library runs, and this is the last call
/// before it does. A read-only implementation answers `NotInstalled` instead of writing. Tests:
/// `locate_records_a_loaded_third_party_plugin_exactly_once_and_nothing_else`.
```

- [ ] **Step 3: Mutation check, run, commit**

Mutation 1: change the constant to `"clap-"` → the domain tripwire and `a_clap_kind_round_trips…` fail;
restore. Mutation 2: in `FolderCatalog::locate` make the claim unconditional (drop the `!mine` test) →
`locate_records…exactly_once…` fails on the "repeated locate rewrote the ledger" assertion (a byte comparison would NOT catch it: `ledger::update` always rewrites identical bytes); restore from a backup copy.

```bash
cargo test -p infamous-domain -p infamous-application -p infamous-adapter-plugins
mise run rs-check
git add crates/domain crates/application crates/adapters/plugins
git commit -m "docs(domain): record why the plugin kind prefix and locate's side effect live where they do"
```

**If the user chooses to fix the `locate` leak instead (not part of this task):** add
`PluginLocator::begin_load(&self, id: &PluginId) -> Result<(), LocateError>` with a default `Ok(())`,
move the ledger claim and `verify_at_load` out of `locate` into it, and call it in
`ClapEffectResolver::create` between `locate` and `start`. Cost: one more trait method and a second lock
acquisition per effect creation; the TOCTOU window widens by one call. That is a separate, three-file task
with its own test; it should not be bundled here.
