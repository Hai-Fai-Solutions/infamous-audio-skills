# Task 22 — M14: one fixture ties the two copies of the scan report together

> Task 22 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** everything (touches `crates/adapters/engine/src/clap/entry.rs` docs, `tests/clap_scan.rs`, `crates/adapters/plugins/src/scanner.rs`, new `contracts/`) · **Shared files (append conflicts possible):** none
> **Gates sub-project 4:** no

**The gap (review M14).** The helper binary (`infamous-plugin-scan`, in the engine crate) prints a
`ScanReport` as JSON; `ProcessScanner` (in the plugins crate) parses it. Both crates declare their own
`ScanReport` and `ScannedPlugin` with identical fields, because an adapter may not depend on another adapter.
The only thing that ties them together is the `real_helper` integration test, which needs a built helper and a
built plugin; a renamed field in one copy shows up late and obscurely.

**The decision.** Keep two copies (the layer rule is worth more than the duplication) and make the *wire
format* a checked-in fixture both crates test against: `contracts/scan-report-v1.json`. Each side asserts
(a) it parses the fixture into the expected values and (b) what it serialises is the same JSON document. Any
change to a field name, a type or the shape fails the tests of whichever side changed, with the fixture as the
reference. A format change must then bump `SCHEMA`, add `scan-report-v2.json` and keep v1's fixture until v1
is dropped.

**Files:**
- Create: `contracts/scan-report-v1.json`
- Modify: `crates/adapters/engine/tests/clap_scan.rs` (test), `crates/adapters/engine/src/clap/entry.rs` (doc comment on `ScanReport`)
- Modify: `crates/adapters/plugins/src/scanner.rs` (test, doc comment on `ScanReport`)

**Interfaces:**
- Consumes: `infamous_adapter_engine::{ScanReport, ScannedPlugin}` (re-exported in `lib.rs`), `infamous_adapter_plugins::{ScanReport, ScannedPlugin, parse_report}`.
- Produces: the fixture file (pure data).

- [ ] **Step 1: Write the fixture and the tests**

`contracts/scan-report-v1.json` (one document, two plugins: every field filled, and every optional one empty):

```json
{
  "schema": 1,
  "plugins": [
    {
      "id": "com.example.full",
      "name": "Full",
      "vendor": "Example Audio",
      "version": "1.2.3",
      "description": "A plugin with everything filled in",
      "features": ["audio-effect", "stereo"]
    },
    {
      "id": "com.example.minimal",
      "name": "Minimal",
      "vendor": "",
      "version": "",
      "description": null,
      "features": []
    }
  ]
}
```

Engine side, `crates/adapters/engine/tests/clap_scan.rs` (extend its import to `use infamous_adapter_engine::{ScanReport, ScannedPlugin, scan_bundle};`):

```rust
const CONTRACT: &str = include_str!("../../../../contracts/scan-report-v1.json");

fn expected_report() -> ScanReport {
    ScanReport {
        schema: ScanReport::SCHEMA,
        plugins: vec![
            ScannedPlugin {
                id: "com.example.full".into(),
                name: "Full".into(),
                vendor: "Example Audio".into(),
                version: "1.2.3".into(),
                description: Some("A plugin with everything filled in".into()),
                features: vec!["audio-effect".into(), "stereo".into()],
            },
            ScannedPlugin {
                id: "com.example.minimal".into(),
                name: "Minimal".into(),
                vendor: String::new(),
                version: String::new(),
                description: None,
                features: Vec::new(),
            },
        ],
    }
}

/// Review finding M14: the helper's output is the wire format the plugins crate parses. Both sides
/// are tested against `contracts/scan-report-v1.json`; this is the writing side.
#[test]
fn the_scan_report_matches_the_shared_contract() {
    let parsed: ScanReport = serde_json::from_str(CONTRACT).unwrap();
    assert_eq!(parsed, expected_report());
    let written = serde_json::to_value(expected_report()).unwrap();
    let contract: serde_json::Value = serde_json::from_str(CONTRACT).unwrap();
    assert_eq!(written, contract, "the helper no longer writes the documented format");
}
```

Plugins side, `scanner.rs` `mod tests`:

```rust
    const CONTRACT: &str = include_str!("../../../../contracts/scan-report-v1.json");

    /// The reading side of the shared contract (`contracts/scan-report-v1.json`); the engine crate
    /// tests the writing side against the same file.
    #[test]
    fn the_scan_report_matches_the_shared_contract() {
        let plugins = parse_report(CONTRACT.as_bytes()).unwrap();
        assert_eq!(plugins.len(), 2);
        assert_eq!(plugins[0].id, "com.example.full");
        assert_eq!(plugins[0].description.as_deref(), Some("A plugin with everything filled in"));
        assert_eq!(plugins[0].features, vec!["audio-effect".to_owned(), "stereo".to_owned()]);
        assert_eq!(plugins[1].description, None);
        assert!(plugins[1].features.is_empty());

        let report = ScanReport {
            schema: ScanReport::SCHEMA,
            plugins,
        };
        let written = serde_json::to_value(&report).unwrap();
        let contract: serde_json::Value = serde_json::from_str(CONTRACT).unwrap();
        assert_eq!(written, contract);
    }
```
(path from `crates/adapters/plugins/src/scanner.rs`: `../../../../contracts/…` — `src` → plugins(1) → adapters(2) → crates(3) → root(4) ✓.)

Doc comments (both `ScanReport` types, one sentence each):
engine: "Written by the helper; the plugins adapter reads it. The two crates keep their own copies because adapters may not depend on each other; `contracts/scan-report-v1.json` is the shared reference both test against."
plugins: the mirror sentence.

- [ ] **Step 2: Run them (characterization, green on arrival)**

Run: `cargo test -p infamous-adapter-engine --test clap_scan the_scan_report && cargo test -p infamous-adapter-plugins --lib the_scan_report`
Expected: PASS. If the `include_str!` path is wrong the compile error names it; fix the number of `../`.

- [ ] **Step 3: Mutation check**

In `crates/adapters/engine/src/clap/entry.rs` put `#[serde(rename = "maker")]` on the `vendor` field of
`ScannedPlugin` (keep the Rust name), run the engine test → FAIL (a parse failure: the fixture has no `maker`
field, so the `unwrap` on the fixture parse panics); restore. Do the same to `plugins/src/scanner.rs` → its test
fails the same way; restore from a backup copy (not `git checkout`, which would also drop uncommitted edits).
Renaming the Rust field `vendor` to `maker` instead does not reach the assertion: the test's struct literal
stops compiling (E0560), so use the serde rename for the mutation.

- [ ] **Step 4: Gate and commit**

```bash
mise run rs-check
git add contracts crates/adapters/engine crates/adapters/plugins
git commit -m "test(plugins): pin the scan report format with a shared contract fixture"
```
