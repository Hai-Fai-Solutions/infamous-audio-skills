# Compressor: replace the v0.11.0 knee with a dB-domain soft knee — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Sub-project:** 2 follow-up (plugin SDK + compressor) — a correction to Task 2/3 of
[`2026-10-16-plugin-sdk`](2026-10-16-plugin-sdk/README.md).

**Goal:** The compressor's ratio knob does what it says: replace the ported v0.11.0 gain curve, whose
"3.0" knee is measured in linear amplitude, with the standard soft knee measured in dB.

**Architecture:** One function changes — `Compressor::gain` in `crates/dsp`. The detector, smoothing,
makeup, wet/dry, the CLAP plugin, the host and the saved plugin state are untouched. There is **no
versioned option**: the decision (spec D15, 2026-10-18) is to replace the curve outright. The golden
fixtures captured from v0.11.0 can no longer match, so they and the git-history-dependent test that
pinned them are retired (this also closes review finding M11).

**Tech Stack:** Rust 1.99 (edition 2024), `infamous-dsp`. No new dependencies; `sha2` leaves
`infamous-dsp`'s dev-dependencies.

**Spec:** [`../specs/2026-10-18-plugin-sdk-design.md`](../specs/2026-10-18-plugin-sdk-design.md) (D15, to
be rewritten in Task 3) and [`../specs/2026-10-14-audiofx-compressor-design.md`](../specs/2026-10-14-audiofx-compressor-design.md)
line 81: *"Soft knee — 6 dB range around threshold where curve transitions linearly from 1:1 to target
ratio."* The v0.11.0 code never implemented that sentence; this plan does.

## Why (verified against `crates/dsp/src/compressor/mod.rs`)

`KNEE_WIDTH = 3.0` is compared with the **linear** envelope. Thresholds are ≤ 0 dB, so `threshold_lin ≤ 1`
and the "full ratio" branch needs `envelope ≥ threshold_lin + 3.0 > 1.0`, which normal audio never
reaches. All compression happens in the knee branch, scaled by `t = (env − (thr − 3)) / 6`, roughly
0.45–0.6. Example: threshold −12 dB, ratio 4:1, input −6 dB: a correct compressor removes 4.5 dB;
this one removes about 2.4 dB (effective ratio about 1.7:1).

## The new curve

Static curve in dB, knee width `W = 6 dB` centred on the threshold `T` (Giannoulis, Massberg & Reiss,
2012, "Digital Dynamic Range Compressor Design"). With `x` the detector level in dB,
`over = x − T`, `slope = 1/ratio − 1` (≤ 0):

| Region | Gain reduction (dB) |
|---|---|
| `2·over < −W` | `0` |
| `2·|over| ≤ W` | `slope · (over + W/2)² / (2W)` |
| `2·over > W` | `slope · over` |

Continuous in value and slope at both knee edges; ratio 1 gives 0 everywhere. Reference values for
`T = −12`, ratio 4: `−30 → 0`, `−15 → 0`, `−12 → −0.5625`, `−9 → −2.25`, `−6 → −4.5`, `0 → −9`.
The envelope detector stays linear-amplitude smoothing (unchanged); only the gain computer changes.

## Global Constraints

- Rust `1.99.0`, edition `2024`; workspace lints apply (`unwrap`/`expect`/`panic` denied outside tests;
  every public item documented). Nothing in `process` may allocate, lock, log or do I/O — `gain` runs on
  the audio thread, so it stays free of allocation (plain `f32` math only).
- Layer rules unchanged: `dsp` depends on `units` only.
- Never commit to `main` or `design/rust-rewrite`. Work on `fix/compressor-db-knee`.
  Commits: Conventional Commits, commitizen hook runs, never `--no-verify`.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`
  and `cargo test --workspace --all-features` must pass after every task (`mise run rs-check`).
- Settings ranges are unchanged (`THRESHOLD_MIN/MAX` −60..0 dB, ratio 1..20) and presets keep their
  numbers; they now sound more compressed because the ratio is honoured.

## Review Focus

1. **Silence and a zero envelope** → gain is exactly 1 and the output is finite (no `log10(0)` → `-inf`/NaN).
   Test: Task 1 `a_zero_envelope_has_unity_gain`.
2. **Ratio 1:1** → the compressor is transparent apart from makeup. Test: Task 1 `a_ratio_of_one_never_reduces_gain`.
3. **Settings at the range edges** (threshold 0 dB and −60 dB, ratio 20) → finite, bounded, continuous
   through the knee. Tests: Task 1 `the_curve_is_continuous_through_both_knee_edges`,
   `output_is_finite_and_bounded_for_threshold_and_ratio_extremes`.
4. **Louder input never yields quieter output** → monotonic. Test: Task 1 `a_louder_input_is_never_quieter_at_the_output`.
5. **The user-facing promise** → a signal `o` dB over the threshold comes out `o / ratio` dB over, once
   past the knee. Test: Task 1 `a_signal_above_the_knee_comes_out_one_ratio_th_over`.
6. **A fresh shallow clone runs the test suite** (no tags, no history). Task 2, Step 6.

## File Structure

```
crates/dsp/src/compressor/mod.rs           gain computer rewritten; legacy-reference test replaced   (Task 1)
crates/dsp/tests/golden_compressor.rs      deleted                                                    (Task 2)
crates/dsp/tests/golden/*                  deleted (fixtures, checksums, capture script)              (Task 2)
crates/dsp/Cargo.toml                      drop the sha2 dev-dependency                               (Task 2)
.github/workflows/ci.yml                   `rust` job back to a shallow checkout; comments fixed      (Task 2)
docs/superpowers/specs/2026-10-18-plugin-sdk-design.md        D15 rewritten, M11/P4 closed            (Task 3)
docs/superpowers/reviews/2026-10-18-subproject-2-…review.md   follow-up table                         (Task 3)
docs/superpowers/plans/2026-10-16-plugin-sdk/{README,task-02,task-03}.md   superseded notes          (Task 3)
```

---

### Task 1: The dB-domain soft knee

**Files:**
- Modify: `crates/dsp/src/compressor/mod.rs` (module doc lines 1–5, `KNEE_WIDTH` line 22–23, struct field
  `threshold_lin`, `new`, `set_settings`, `gain` lines 80–100, the `tests` module)

**Interfaces:**
- Consumes: `CompressorSettings { threshold: Db, ratio: f32, … }` (unchanged), `Db(pub f32)`.
- Produces: no public change. Private `fn reduction_db(&self, level_db: f32) -> f32` (≤ 0) and
  `fn gain(&self, envelope: f32) -> f32` (linear, ≤ 1). The `threshold_lin` field is removed.

- [ ] **Step 1: Create the branch**

```bash
git checkout -b fix/compressor-db-knee
```

- [ ] **Step 2: Replace the bit-identity test with the new curve's tests (red)**

In the `tests` module of `crates/dsp/src/compressor/mod.rs`, delete the whole `legacy` function and the
test `mono_output_is_bit_identical_to_v0_11_0`, and add (the `noise` and `settings` helpers stay):

```rust
    /// A fast-attack compressor with no makeup, fully wet, for measuring the static curve.
    fn at(threshold_db: f32, ratio: f32) -> Compressor {
        Compressor::new(
            SampleRate(48_000),
            CompressorSettings {
                threshold: Db(threshold_db),
                ratio,
                attack: Milliseconds(0.1),
                release: Milliseconds(100.0),
                makeup: Db(0.0),
                wet_pct: 100.0,
            },
        )
    }

    #[test]
    fn the_curve_is_the_standard_db_soft_knee() {
        let c = at(-12.0, 4.0);
        // (level in dB, expected gain reduction in dB): below the knee, both edges, the
        // threshold itself, and well above the knee.
        for (level, expected) in [
            (-30.0, 0.0),
            (-15.0, 0.0),
            (-12.0, -0.5625),
            (-9.0, -2.25),
            (-6.0, -4.5),
            (0.0, -9.0),
        ] {
            let got = c.reduction_db(level);
            assert!(
                (got - expected).abs() < 1e-4,
                "{level} dB: got {got}, expected {expected}"
            );
        }
    }

    #[test]
    fn the_curve_is_continuous_through_both_knee_edges() {
        for ratio in [1.5_f32, 4.0, 20.0] {
            let c = at(-12.0, ratio);
            let mut previous = c.reduction_db(-40.0);
            let mut level = -39.99_f32;
            while level < 6.0 {
                let now = c.reduction_db(level);
                assert!(
                    (now - previous).abs() < 0.011,
                    "ratio {ratio}: jump {previous} -> {now} at {level} dB"
                );
                previous = now;
                level += 0.01;
            }
        }
    }

    #[test]
    fn a_louder_input_is_never_quieter_at_the_output() {
        let c = at(-18.0, 8.0);
        let mut last = f32::NEG_INFINITY;
        let mut level = -60.0_f32;
        while level <= 6.0 {
            let out = level + c.reduction_db(level);
            assert!(out >= last - 1e-5, "output fell at {level} dB");
            last = out;
            level += 0.05;
        }
    }

    #[test]
    fn a_ratio_of_one_never_reduces_gain() {
        let c = at(-20.0, 1.0);
        for level in [-60.0, -20.0, -10.0, 0.0, 6.0] {
            assert_eq!(c.reduction_db(level), 0.0, "{level} dB");
        }
    }

    #[test]
    fn a_zero_envelope_has_unity_gain() {
        let c = at(-60.0, 20.0);
        assert_eq!(c.gain(0.0), 1.0);
        assert!(c.gain(f32::MIN_POSITIVE).is_finite());
    }

    #[test]
    fn a_signal_above_the_knee_comes_out_one_ratio_th_over() {
        // 0.5 is about -6.02 dB, i.e. about 5.98 dB over a -12 dB threshold: past the knee
        // (+3 dB), so a 4:1 compressor leaves it about 1.49 dB over.
        let mut c = at(-12.0, 4.0);
        let mut block = vec![0.5_f32; 48_000];
        c.process_mono(&mut block);
        let in_over = 20.0 * 0.5_f32.log10() + 12.0;
        let out_over = 20.0 * block[47_999].log10() + 12.0;
        assert!(
            (out_over - in_over / 4.0).abs() < 0.01,
            "{out_over} dB over, expected {}",
            in_over / 4.0
        );
    }

    #[test]
    fn output_is_finite_and_bounded_for_threshold_and_ratio_extremes() {
        for threshold in [0.0_f32, -60.0] {
            for ratio in [1.0_f32, 20.0] {
                let mut out = noise(10_000, 13);
                at(threshold, ratio).process_mono(&mut out);
                assert!(
                    out.iter().all(|v| v.is_finite() && v.abs() <= 1.0),
                    "threshold {threshold}, ratio {ratio}"
                );
            }
        }
    }
```

- [ ] **Step 3: Run the tests to see them fail**

Run: `cargo test -p infamous-dsp compressor::tests 2>&1 | tail -30`
Expected: compile error `no method named reduction_db` (red for the right reason).

- [ ] **Step 4: Implement the curve**

Replace the module doc (lines 1–5) with:

```rust
//! A VCA feed-forward compressor with a soft knee measured in dB.
//!
//! The gain computer is the standard static curve (Giannoulis, Massberg and Reiss, 2012): a 6 dB
//! knee centred on the threshold, linear in dB above it. The detector, the attack/release
//! smoothing and the factory presets are those of infamous-audio v0.11.0; its gain curve was not
//! kept, because it measured the knee in linear amplitude and so never reached the set ratio.
```

(Keep whatever remains of the existing module doc after line 5 if there is any; read the file first.)
Replace `KNEE_WIDTH` and its doc:

```rust
/// Width of the soft knee, centred on the threshold, in dB.
const KNEE_WIDTH_DB: f32 = 6.0;
/// Envelope values below this count as silence (-180 dB), so `log10` never sees zero.
const SILENCE: f32 = 1.0e-9;
```

Remove the `threshold_lin: f32` field and its two assignments (in `new` and `set_settings`). Replace
`gain` with:

```rust
    /// Gain reduction in dB (zero or negative) for a detector level of `level_db`.
    fn reduction_db(&self, level_db: f32) -> f32 {
        let slope = 1.0 / self.settings.ratio - 1.0;
        let over = level_db - self.settings.threshold.0;
        if 2.0 * over < -KNEE_WIDTH_DB {
            0.0
        } else if 2.0 * over.abs() <= KNEE_WIDTH_DB {
            let into_knee = over + KNEE_WIDTH_DB / 2.0;
            slope * into_knee * into_knee / (2.0 * KNEE_WIDTH_DB)
        } else {
            slope * over
        }
    }

    /// Linear gain for an envelope value.
    fn gain(&self, envelope: f32) -> f32 {
        let level_db = 20.0 * envelope.max(SILENCE).log10();
        let reduction = self.reduction_db(level_db);
        if reduction == 0.0 {
            1.0
        } else {
            10.0_f32.powf(reduction / 20.0)
        }
    }
```

- [ ] **Step 5: Run the dsp tests**

Run: `cargo test -p infamous-dsp 2>&1 | tail -30`
Expected: all `compressor::tests` pass. `golden_compressor` now **fails** (three `*_matches_v0_11_0`
tests): expected, Task 2 removes it. `ratio` is clamped to ≥ 1 by `clamped()`, so `slope` is finite.

- [ ] **Step 6: Run everything that hosts the compressor**

Run: `cargo test -p infamous-adapter-engine --test clap_effect --test clap_params --test clap_state 2>&1 | tail -20`
Expected: PASS. These compare the hosted plugin with `Compressor::new(...)` run directly, so they follow
the new curve; the saved-state fixture `compressor-state-0.11.0.bin` holds parameter values only and
still loads. If a test fails because it hard-codes an expected level, fix the expectation to the new
curve (derive it from the table above, do not weaken the assertion) and note it in the commit body.

- [ ] **Step 7: Commit**

```bash
git add crates/dsp/src/compressor/mod.rs
git commit -m "fix(dsp): measure the compressor's soft knee in dB

The v0.11.0 curve compared a 3.0 knee with the linear envelope, so full ratio was
never reached: a 4:1 setting behaved like about 1.7:1. Use the standard 6 dB
dB-domain knee. Audible change: the same settings now compress more. Detector,
smoothing, makeup and presets are unchanged."
```

(The golden test still fails at this commit; Task 2 follows immediately. If the executor must keep every
commit green, do Task 2 Steps 1–4 first and commit both together.)

---

### Task 2: Retire the v0.11.0 golden fixtures and the git-history dependency

**Files:**
- Delete: `crates/dsp/tests/golden_compressor.rs`, `crates/dsp/tests/golden/` (all five files)
- Modify: `crates/dsp/Cargo.toml` (remove `[dev-dependencies] sha2`), `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: Task 1's curve.
- Produces: nothing for later tasks; removes the need for tags and history in `cargo test`.

- [ ] **Step 1: Delete the fixtures and their test**

```bash
git rm -r crates/dsp/tests/golden crates/dsp/tests/golden_compressor.rs
```

- [ ] **Step 2: Drop the dev-dependency**

In `crates/dsp/Cargo.toml` delete the `[dev-dependencies]` table (`sha2.workspace = true`). `sha2` stays in
the workspace: `infamous-adapter-plugins` still uses it.

Run: `grep -rn "sha2" crates/dsp` — expect no output. Then `cargo build -p infamous-dsp --tests`.

- [ ] **Step 3: Return the `rust` CI job to a shallow checkout**

In `.github/workflows/ci.yml`, in the `rust` job (the one with the `os: [ubuntu-latest, macos-latest]`
matrix), replace the comment and `fetch-depth: 0` block with a plain `- uses: actions/checkout@v4`.
Leave the `secrets` job's `fetch-depth: 0` (gitleaks scans history) alone.

In the `package-plugins` job, reword the comment to drop the golden/tag explanation:

```yaml
      # The default shallow clone is enough: nothing here needs tags or history.
      # `package-plugins --include-test-fixtures` is a plain `cargo build` of the two plugin
      # crates; the default packages only the compressor, and the flag is how this job obtains
      # the test fixture, which release packaging never ships. `clap-validator` only loads the
      # packaged bundles.
      - uses: actions/checkout@v4
```

Run: `python3 -c "import yaml,sys; yaml.safe_load(open('.github/workflows/ci.yml')); print('ok')"`
Expected: `ok`.

- [ ] **Step 4: Gate**

Run: `mise run rs-check`
Expected: exit 0.

- [ ] **Step 5: Prove the shallow clone works**

```bash
rm -rf "$SCRATCH/shallow" && git clone --depth 1 --no-tags "file://$PWD" "$SCRATCH/shallow"
cd "$SCRATCH/shallow" && git checkout -q fix/compressor-db-knee 2>/dev/null || true
cargo test -p infamous-dsp 2>&1 | tail -5
```
(`$SCRATCH` is any scratch directory outside the repo; clone from the working branch after Step 6's
commit if the checkout above cannot see it.) Expected: PASS with no tags or history present.

- [ ] **Step 6: Commit**

```bash
git add -A crates/dsp .github/workflows/ci.yml
git commit -m "test(dsp): retire the v0.11.0 compressor golden fixtures

The fixtures pinned the old knee and needed the v0.11.0 tag and full history, which forced
fetch-depth 0 on the rust CI job. The curve is now covered by analytic tests."
```

---

### Task 3: Records, spec and ledger

**Files:**
- Modify: `docs/superpowers/specs/2026-10-18-plugin-sdk-design.md`,
  `docs/superpowers/reviews/2026-10-18-subproject-2-plugin-sdk-conformance-review.md`,
  `docs/superpowers/plans/2026-10-16-plugin-sdk/{README.md,task-02-dsp-compressor.md,task-03-compressor-golden.md,LEDGER.md}`,
  `crates/dsp/src/compressor/preset.rs` (module doc only)

**Interfaces:** none (documentation).

- [ ] **Step 1: Rewrite D15 in the spec**

Replace the D15 row with:

```markdown
| D15 | The compressor's soft knee is measured in **dB** (6 dB centred on the threshold, the standard curve). The ported v0.11.0 curve measured it in linear amplitude and never reached the set ratio; it was replaced outright on 2026-10-18 (plan `2026-10-18-compressor-db-knee`). The v0.11.0 golden fixtures were retired. Existing projects sound more compressed at the same settings; saved plugin state is unaffected. |
```

In "Known gaps" remove **M11**; in "Decisions needing the user" strike item 3 as decided
("replace outright, 2026-10-18"). In the "Architecture" bullet about the compressor DSP, change
"bit-identical to v0.11.0 (golden fixtures)" to "level-compatible with v0.11.0's detector and presets;
the gain curve is the standard dB-knee".

- [ ] **Step 2: Update the review's follow-up table**

In the conformance review, add rows: `P4, M11 — resolved by plan 2026-10-18-compressor-db-knee`, and
edit the Strengths line "Golden compressor fixtures … worst-case difference 0" by appending
" (retired 2026-10-18; see the follow-up table)".

- [ ] **Step 3: Mark the old plan tasks superseded**

At the top of `task-02-dsp-compressor.md` and `task-03-compressor-golden.md`, and as a new final entry in
`LEDGER.md`, add:

```markdown
> **Superseded 2026-10-18** by [`../2026-10-18-compressor-db-knee.md`](../2026-10-18-compressor-db-knee.md):
> the bit-identical v0.11.0 curve and its golden fixtures were replaced by a dB-domain soft knee.
> Kept as the historical record of how the port was verified.
```

In `crates/dsp/src/compressor/preset.rs` change line 1 only if it claims audio identity; the preset
numbers are still v0.11.0's, so `//! Factory presets of the compressor (the five of v0.11.0).` stays.

- [ ] **Step 4: Final gate and commit**

Run: `mise run rs-check` — Expected: exit 0. Then `mise run plugin-validate` if `clap-validator` is
installed (the compressor still reports the same parameters, so the 34/0/10 result should be unchanged;
say in the PR if it was not run).

```bash
git add -A docs crates/dsp/src/compressor/preset.rs
git commit -m "docs: record the compressor's move to a dB soft knee (D15)"
```

---

## Self-review

- **Spec coverage:** D15 decision (replace outright) → Task 1; fixtures/CI history dependency (M11) →
  Task 2; spec/ledger/review records → Task 3. The compressor design spec's own "6 dB soft knee" line is
  now true.
- **Placeholders:** none; the only conditional is Task 1 Step 6's instruction for a hard-coded level.
- **Type consistency:** `reduction_db(&self, f32) -> f32`, `gain(&self, f32) -> f32`, `KNEE_WIDTH_DB`,
  `SILENCE` are used identically in the tests and the implementation; `threshold_lin` is removed from all
  three places it appeared (field, `new`, `set_settings`).
- **Review Focus:** every item maps to a named test or step.

## Not in this plan

A knee-width or detector-in-dB option, a versioned curve flag, look-ahead, or other compressor features.
Automated listening comparison against v0.11.0 is dropped on purpose: the old curve is the thing being
fixed.
