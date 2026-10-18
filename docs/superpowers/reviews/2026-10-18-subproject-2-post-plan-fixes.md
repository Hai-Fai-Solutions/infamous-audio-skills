# Sub-project 2 (plugin SDK + compressor + CLAP host) — fixes made after the plan's 21 tasks

**Sub-project:** 2 — Plugin SDK + compressor + CLAP host
**Covers:** commits `ea1f0c2..8025568` that are fixes rather than plan tasks; written 2026-10-18 from
`git log`, `git show` of every commit named below and the code comments that cite them (conformance review
finding M16, problem P5).
**Not covered:** the conformance review's own findings (I1–I4, M1–M17) — see
[`2026-10-18-subproject-2-plugin-sdk-conformance-review.md`](2026-10-18-subproject-2-plugin-sdk-conformance-review.md)
and the follow-ups plan `../plans/2026-10-18-plugin-sdk-followups/`.

## Two numbering schemes, one trap

Code comments cite "review finding M3", "P10", "H-1", "final review L-4". Those ids come from the
**per-task reviews and the final review of the plan's execution**, not from the conformance review (whose
M1…M17 are different findings). `M3` in `engine.rs:43` is "bound the restart rebuilds"; the conformance
review's `M3` is "a failed rebuild is silent". The follow-ups plan then reused some of the same labels in
new comments (for example `catalog.rs:732` "Review finding M5" is the conformance M5, parallel scans; the
`M5` at `catalog.rs:421` is the per-task M5, the read-only catalog). When you read a comment, check which
review it means.

## How much of the numbering could be verified

No commit message of this range contains an id such as "Fix 1", "L-3" or "M4"; the ids live in code
comments (`grep -rn "final review" crates xtask plugins`) and in the plan ledgers. Per row:

- **Verified** = the id is cited in a code comment that sits in the code the commit changed.
- **Not cited** = no comment or commit message anywhere in the tree uses the id; the row is matched by
  content alone and the id comes from the conformance review's wording ("Fix 1–3, L-1..L-6, M-1..M6")
  and the ordering of the commits. This applies to **L-2** and **L-5**, and to the "M-1" race fix
  (the review's "M-1..M6" appears to count it before M1; no comment says so).

## Final review of the execution (2026-10-18)

| Id | Commit | Numbering | What was wrong → what changed |
|---|---|---|---|
| Fix 1 | `c371153` | verified (`engine.rs:48`, `283`, `338`, `501`, `1711`) | A restart refused by the rebuild budget was dropped (`poll` had already consumed the flag), so a latency change stayed wrong → refused slots keep a restart-pending bit and are retried; a rebuild that bails on message-ring capacity refunds its budget charge and stays pending. |
| Fix 2 | `8ea9014` | verified (`catalog.rs:448`, `tests/catalog.rs:390`) | Every `plugin` subcommand, even `list`, opened the mutable catalog, ran crash recovery and wiped a running app's `active` list → only install/uninstall/enable/disable open it; `list` and `scan` use `open_read_only_scanning` (scans, never recovers or rewrites). |
| Fix 3 | `d8c72bf` | verified (`xtask/src/package.rs:10`, `test-fixture/src/lib.rs:20`, `real_helper.rs:133`) | `package-plugins` shipped the misbehaving test fixture as first-party → the default packages only the compressor; `--include-test-fixtures` is explicit (CI validation, the `plugin-validate` task); a default run removes a stale fixture. |
| L-1 | `7980d01` | verified (`manifest.rs:64`, `212`) | A manifest of a foreign schema was read as schema 1 → rejected, fail closed. |
| L-2 | `fa0171e` | **not cited** | The restart carry-over's stale-caller residual was undocumented → documented on `same_effects` (comment only). |
| L-3 | `6c67f4e` | verified (`engine.rs:1845`, `factory.rs:151`, `stem.rs:73`, `engine_ports.rs:68`) | Slot parameters were bound by display name only → bound by group path plus name (`EffectParam::slot_key`). |
| L-4 | `4984781` | verified (`catalog.rs:375`) | The manifest's read-modify-write race was undocumented → documented on `temporary_manifest` (comment only). |
| L-5 | `aaec073` | **not cited**; the commit message does not number it | `mise.toml` gave a wrong reason for the six excluded fixture suites → corrected: 2 fail from the fail knob, 3 from the fixture calling `clap_host_latency::changed` from `process()`, 1 (`param-fuzz-basic` in the message) crashed the validator itself. (The 2026-10-16 plugin SDK ledger erratum names the six tests differently; the fuzz attribution is still unverified, see the conformance review's "Not verified" list.) |
| L-6 | `7619bd5` | verified (`package.rs:178`, `355`, `real_helper.rs:236`) | The manifest recorded xtask's own version → it records each plugin crate's version from `cargo metadata`, and a round-trip test pins it to what the bundle reports. |

## Per-task review fixes (2026-10-16 … 17)

The "M1…M6" ids are cited in code comments, so the table gives the comment. The commit messages do not
carry them.

| Id | Commit | Numbering | What was wrong → what changed |
|---|---|---|---|
| (M-1 race) | `d62ea71` | **not cited** | A queued parameter change could be popped and then not delivered (capacity check after the pop; drain also ran before `ensure_processing_started`) → the check guards the pop and the block starts first. |
| (hostile output) | `2610895` | none | Output events were stored in a Vec-backed `EventBuffer` that could grow on the audio thread → an `OutputEventCounter` counts them without storing. |
| (dropped ids) | `3d65580` | none | A change with an id `ClapId::from_raw` rejects was popped and discarded → counted, surfaced as `ControlEvent::DroppedChanges`. |
| H-1 | `a256e70` | verified (`live.rs:456`, `engine.rs:1175`, `clap_realtime.rs:132`) | Changes made while stopped, syncing or paused never reached the plugin → queued changes go through CLAP `flush_active`; declined while the device is lost. Commit also fixes P1, P2, P9, P10 and P11 of the Task 19 findings (see below). |
| M1 | `74969c7` | verified (`engine.rs:457`) | A rebuild that could not be delivered corrupted the latency map → new latencies are computed aside and committed only after delivery. |
| M2 | `1fa8071` | verified (`engine.rs:397`, `496`) | The bail-path drop order of `rebuild_restarted` was accidental → explicit (controls declared before chains, `drop(messages)`). |
| M3 | `9408abc` | verified (`engine.rs:43`, `196`, `280`, `290`) | A flapping plugin rebuilt its chain on every poll → 3 rebuilds per slot per 10 s window, a warning per window. |
| M4 | `ff26d34` | verified (`engine.rs:218`, `factory.rs:149`, `clap_lifecycle.rs:78`) | A plugin that cannot save state lost its edits on a rebuild → current parameter values are carried over and applied at creation. |
| M5 | `9a53363` | verified (`catalog.rs:421`) | Non-plugin CLI commands rewrote the crash ledger → they open the inert read-only catalog. |
| M6 | `a375879` | verified (`catalog.rs:370`, `918`) | Two processes shared one manifest temp name → the name carries the pid. |
| (scan) | `36a4426`, `567814e` | none | A hung or forking bundle could outlive the scan and freeze the catalog → the helper runs in its own process group, killed on every outcome from the id captured at spawn; pipe drain bounded by the deadline; report capped at 8 MiB. |
| (trust) | `baae358`, `913f145` | none | A bundle could change between scan and load; a corrupt state file forgot the suspects → `locate` re-hashes against the manifest; a corrupt state file loads as `unverified` and every third-party plugin needs confirmation. |

P2, P9, P10 and P11 are findings of the 2026-10-16 review (`2026-10-16-subproject-2-plugin-sdk-review.md`):
`pending` values masking what the plugin reports (`control.rs:211`), the block-size contract
(`clap_effect.rs:156`), validate-before-apply on multi-copy slots (`effect_control.rs:258`) and the
rate-limited placeholder warning (`factory.rs`). They were fixed in `a256e70` together with H-1 (Task 19 of
the original plan, `task-19-review-fixes.md`).

## What these fixes did not close

Everything in the conformance review; the follow-ups plan does, and its outcome (including what could not be
verified) is in the review's "Follow-up status" table.
