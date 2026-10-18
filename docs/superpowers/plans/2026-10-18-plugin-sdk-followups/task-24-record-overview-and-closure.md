# Task 24 — M16 (part 2) and closure: record the post-plan fixes, correct the overview, close the review

> Task 24 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> Documentation only.
>
> **Depends on:** Tasks 1–23 (it reports their outcome) · **Can run in parallel with:** nothing · **Shared files (append conflicts possible):** `docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md`, `docs/superpowers/specs/2026-10-18-plugin-sdk-design.md`, the review, the app-shell README
> **Gates sub-project 4:** no

Three jobs, one commit each is acceptable but a single commit is the default:

1. **P5 / M16.** The fixes made after the plan's 21 tasks ("final review" Fix 1–3, L-1…L-6, and the per-task
   review fixes M1…M6, P-series, H-1) live only in commit messages and code comments. Write them down.
2. **P1.** The architecture overview still says "signed manifest", "sample-accurate CLAP events" and puts the
   editor inside the plugin; the plugin SDK spec says otherwise (D10, D14) and the code agrees with the spec.
3. **Closure.** Mark the review's follow-ups, the spec's "Known gaps" and the app-shell plan's prerequisites as
   closed by this plan.

**Files:**
- Create: `docs/superpowers/reviews/2026-10-18-subproject-2-post-plan-fixes.md`
- Modify: `docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md` (§5 CLAP hosting, §6 Trust / Locations / Editors, decision D13)
- Modify: `docs/superpowers/specs/2026-10-18-plugin-sdk-design.md` ("Known gaps")
- Modify: `docs/superpowers/reviews/2026-10-18-subproject-2-plugin-sdk-conformance-review.md` ("Follow-up status")
- Modify: `docs/superpowers/plans/2026-10-18-app-shell/README.md` ("Sub-project 2 prerequisites")

**Interfaces:** none.

- [ ] **Step 1: Inventory — read what the post-plan fixes were**

```fish
git log --format='%h %ad %s' --date=short ea1f0c2..8025568 | grep -E ' (fix|docs)\((engine|plugins|cli|xtask|mise)\)'
grep -rn "final review \(Fix\|L-\)" crates xtask apps mise.toml --include='*.rs' --include='*.toml' | head -40
git show -s --format='%h %s%n%b' aaec073
```
The table in Step 2 was drawn from `8e67782`; confirm each hash exists and each description matches its
commit message. `aaec073` is believed to be L-5 (the corrected exclusion reasons in `mise.toml`): read its
message and put "L-5" only if it says so; otherwise write "(unnumbered)".

- [ ] **Step 2: Write the record**

Create `docs/superpowers/reviews/2026-10-18-subproject-2-post-plan-fixes.md` (the naming rule: the file name
and the header both name the sub-project):

```markdown
# Sub-project 2 (plugin SDK + compressor + CLAP host) — fixes made after the plan's 21 tasks

**Sub-project:** 2 — Plugin SDK + compressor + CLAP host
**Covers:** commits `ea1f0c2..8025568` that are fixes rather than plan tasks; written 2026-10-18 from the
commit log and the code comments (conformance review finding M16, problem P5).
**Not covered:** the conformance review's own findings (I1–I4, M1–M17) — see
[`2026-10-18-subproject-2-plugin-sdk-conformance-review.md`](2026-10-18-subproject-2-plugin-sdk-conformance-review.md)
and the follow-ups plan.

## Two numbering schemes, one trap

Code comments cite "review finding M3", "P10", "H-1", "final review L-4". Those ids come from the
**per-task reviews and the final review of the plan's execution**, not from the conformance review (whose
M1…M17 are different findings). `M3` in `engine.rs` is "bound the restart rebuilds"; the conformance
review's `M3` is "a failed rebuild is silent". When you read a comment, check which review it means.

## Final review of the execution (2026-10-18)

| Id | Commit | What was wrong → what changed |
|---|---|---|
| Fix 1 | `c371153` | A restart refused by the rebuild budget was dropped, so a latency change stayed wrong → refused slots stay `pending` and are retried; a rebuild that bails on the message ring refunds its charge. |
| Fix 2 | `8ea9014` | `plugin list`/`scan` opened the catalog mutably and wiped a running app's `active` list → they open the read-only scanning catalog. |
| Fix 3 | `d8c72bf` | `package-plugins` shipped the misbehaving test fixture → default output is the shippable set; `--include-test-fixtures` is explicit (CI validation only). |
| L-1 | `7980d01` | A manifest of a foreign schema was read as schema 1 → rejected (fail closed). |
| L-2 | `fa0171e` | The restart carry-over's stale-caller residual was undocumented → documented on `same_effects`. |
| L-3 | `6c67f4e` | Slot parameters were bound by display name only → bound by group path + name (`EffectParam::slot_key`). |
| L-4 | `4984781` | The manifest's read-modify-write race was undocumented → documented on `temporary_manifest`. |
| L-5 | `aaec073` | (verify in Step 1) `mise.toml` gave wrong reasons for the six excluded fixture suites → corrected. |
| L-6 | `7619bd5` | The manifest recorded xtask's own version → it records the plugin crate's version. |

## Per-task review fixes (2026-10-16 … 17)

| Id | Commit | What was wrong → what changed |
|---|---|---|
| (M-1 race) | `d62ea71` | A queued parameter change could be popped and then not delivered → the capacity check comes before the pop. |
| (hostile output) | `2610895` | Output events were stored in a `Vec` that could grow on the audio thread → they are counted. |
| (H-1) | `a256e70` | Changes made while paused never reached the plugin → `flush_params` through CLAP's `flush_active`; declined while the device is lost. |
| (dropped ids) | `3d65580` | Changes with an invalid CLAP id vanished → counted and reported. |
| M1 | `74969c7` | A rebuild that could not be delivered corrupted the latency map → bookkeeping written only on delivery. |
| M2 | `1fa8071` | Bail-path drop order of a rebuild was implicit → explicit. |
| M3 | `9408abc` | A flapping plugin could rebuild its chain on every poll → bounded per window. |
| M4 | `ff26d34` | A plugin that cannot save state lost its edits on a rebuild → current parameters carried over. |
| M5 | `9a53363` | Non-plugin CLI commands rewrote the crash ledger → they open the inert catalog. |
| M6 | `a375879` | Two processes shared one manifest temp name → the name carries the pid. |
| (scan) | `36a4426`, `567814e` | A hung or forking bundle could outlive the scan → the helper's process group is killed, from the id captured at spawn; pipe drain bounded. |
| (trust) | `baae358`, `913f145` | A bundle could change after the scan; a corrupt state file forgot the suspects → `locate` re-hashes; a corrupt file makes every third-party plugin need confirmation. |

(P2, P9, P10, P11 are the Task 19 findings: pending values expiring on `poll`, the block contract,
validate-before-apply on multi-copy slots, the rate-limited placeholder warning; they are in `a256e70`.)

## What these fixes did not close

Everything in the conformance review; the follow-ups plan does.
```

Use the real commit subjects when they differ from the one-line summaries above; the hashes are the
authority.

- [ ] **Step 3: Correct the architecture overview**

In `specs/2026-10-15-rust-architecture-overview-design.md`:

1. §5 "CLAP hosting": replace `parameter\n  changes as sample-accurate CLAP events;` with
   `parameter\n  changes as CLAP events delivered at the start of the next block (block-granular, plugin SDK spec D10);`.
2. §6 "Trust": replace `SHA-256 plus a signed manifest (pattern of the\n  existing separation installer)` with
   `SHA-256 against a manifest (the manifest is unsigned until distribution, sub-project 10; see the trust notes in\n  \`crates/adapters/plugins/src/manifest.rs\`)`.
3. §6 "Locations": append `(the link into the DAW folders is not implemented; it belongs to distribution)`.
4. §6 "Editors": replace the whole bullet by

```markdown
- **Editors:** plugin GUIs are not hosted (plugin SDK spec D14). The app drives plugin parameters through
  its own generic panel built from CLAP parameter metadata with `ui-kit` controls; the same metadata serves
  automation and MCP. Plugin-specific displays (gain-reduction meter, curves) are app UI. A plugin editor
  for use inside a DAW is a separate, later decision.
```
5. Decision table row D13: append ` — **deferred**: no plugin editors are hosted for now (plugin SDK spec D14); if editors return, this is how they open.`

- [ ] **Step 4: Close the loop**

* Plugin SDK spec "Known gaps": replace the list with

```markdown
## Known gaps

Closed by [`../plans/2026-10-18-plugin-sdk-followups/`](../plans/2026-10-18-plugin-sdk-followups/README.md)
(2026-10-18…): I1, I2 (prerequisites of sub-project 4), I3, I4, M1–M10, M12, M14–M17 and M8/P6.
Accepted and documented rather than fixed: M13 (three small layering leaks; see Task 21 of that plan),
M11 and P4 (closed earlier by the compressor dB-knee plan). Residual, by design: block-granular
automation (D10), in-process hosting (D13), an unsigned manifest and the TOCTOU window before `dlopen`
(trust notes in `manifest.rs`), a parameter edit made within the last audio block before a device loss
(Task 1), a restart that turns a plugin into a placeholder is still reported as a restart (Task 4).
```
  Adjust the list to what is actually `done` in the follow-ups ledger when you write it.
* The conformance review's "Follow-up status" table: change the rows `I3, I4, M1–M17` to
  "Closed by plan `2026-10-18-plugin-sdk-followups`" with the per-finding task numbers from its README, and
  `I1, I2` likewise. (The review is a historical record: only that table changes.)
* `plans/2026-10-18-app-shell/README.md`: in "Sub-project 2 prerequisites", mark I1 and I2 "**done** by
  follow-ups Tasks 1–3" and delete the sentence "neither is covered by any task below yet".

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check          # docs only; must still be green
git add docs
git commit -m "docs(plugins): record the post-plan fixes, correct the overview and close the review follow-ups"
```
