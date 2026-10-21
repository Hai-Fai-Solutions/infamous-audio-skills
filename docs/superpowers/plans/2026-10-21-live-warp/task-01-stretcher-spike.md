# Task 1 — Spike: stretcher listening renders and verdict

> Task 1 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) and section 2 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 2, 3, 9 · **Shared files:** none

**This is a spike (L12): its code is throwaway, its output is a decision record.** It renders the
same material through Signalsmith Stretch and Bungee so the human can listen, and measures CPU and
latency. Nothing here is product code; the example lives under `spikes/` and is deleted at the end of
the task (the commit keeps only the results document).

**Files:**
- Create (temporary, not committed): `spikes/stretch-listening/` — a standalone Cargo project
  outside the workspace (its own `Cargo.toml` with `[workspace]` empty), using `ssstretch` (or the
  `signalsmith-stretch` wrapper, whichever Task 0 found usable) and `bungee-rs`, plus `hound`
- Create (committed): `docs/superpowers/spikes/2026-10-21-stretcher-listening.md`
- Create (not committed): renders under `/tmp/stretch-listening/`

- [ ] **Step 1: Material**

Use 6a's committed fixtures `crates/mir/tests/fixtures/{drums_100,rehearsal}.wav` (mono) and one
stereo full-band excerpt the human names (30 s). If the rehearsal fixture is missing, ask the human
for a file.

- [ ] **Step 2: Render**

For each file and each stretcher, render offline (whole file, block 512) at:
`speed 0.5`, `speed 0.8`, `speed 1.25`, `pitch +3 st at speed 1`, `pitch −3 st at speed 1`, and a
"steady" stand-in: speed alternating 0.97 / 1.03 every 4 beats of 0.6 s (the kind of rate changes a
steady-tempo plan makes). Write `/tmp/stretch-listening/<file>-<stretcher>-<case>.wav` (16-bit).

- [ ] **Step 3: Measure**

For each stretcher: real-time factor per stereo stem at 48 kHz in **release** mode (render time /
audio time), the reported input and output latency in samples, and whether `process` allocates
(wrap one block in `assert_no_alloc` in the spike).

- [ ] **Step 4: Ask the human to listen and decide**

STOP and ask the human to listen to the renders (list the files by case) and answer, per case,
which stretcher sounds better, and overall: **keep Signalsmith as the default** (spec L6) or **make
Bungee the default**. Record the answers verbatim.

- [ ] **Step 5: Write the record**

`docs/superpowers/spikes/2026-10-21-stretcher-listening.md`: the question; the material; the cases;
the table of measurements; the human's verdict per case and overall; the consequence for the plan
("default stays Signalsmith" or "Task 9 changes `StretcherKind::default()` to `Bungee`" — in the
latter case also fix Task 9's file in the same commit and note it in your report).

- [ ] **Step 6: Clean up and commit**

```sh
rm -rf spikes/stretch-listening /tmp/stretch-listening
git add docs/superpowers/spikes/2026-10-21-stretcher-listening.md docs/superpowers/plans/2026-10-21-live-warp
git commit -m "docs(live-warp): stretcher listening spike — measurements and the verdict"
```
