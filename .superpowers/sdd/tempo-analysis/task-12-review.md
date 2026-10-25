# Task 12 review — sub-project 6a (tempo analysis): ui-kit grid lines, bar ticks, snapping, curve geometry

Reviewed: `bafa808..e4551fa` (worktree `ta-12`, branch `feat/tempo-analysis-task-12`). Spec checked: T5, T6, T11, T13 and
section 5 (ruler, grid overlay, curve lane, snapping). Later tasks checked for how they use the API: Task 13 (views),
Task 14 (`grid_beats`, `snap_outcome` in `commands_for`), Task 15 (Alt).

**Spec compliance: ✅** · **Quality: not approved yet.** I1 and I2 need fixing (or, for I1, a decision); the rest is minor.

## Verification

- `cargo test --release -p infamous-ui-kit`: all pass (52 timeline tests). `--no-default-features`: 215 pass. The headless
  dependency tree is only `thiserror`: no vizia, skia or accesskit. No colours at all in the new files.
- Perf test `a_three_hour_grid_is_cheap_to_query_when_zoomed_in` also passes in **debug** (the whole filtered run takes
  0.02 s against a 500 ms bound). It will not flake, but it also cannot catch a regression (see M13 below).
- Probe tests on a scratch copy:
  - Sweep over beats per bar 2..=7, 40 000 beats, widths 200, 1 000 and 3 840 px, from 100 px per beat down to
    < 0.001 px per beat. Bar lines are always ≥ 6 px apart. There are no beat lines below 6 px per beat. Lines are
    strictly increasing and their count stays bounded by the width. Labels are ≥ 40 px apart and never missing when
    ≥ 4 bars are visible. ✅
  - Viewport edges: when the view is exactly 1 000…11 000, the beats on both edges are drawn (px 0 and 100). A grid
    that starts after the view, or ends before it, draws nothing. ✅
  - u64 extremes (frames near `u64::MAX`, `i64::MIN`/`MAX` bar numbers, `total = u64::MAX`): no panic. ✅
  - The intro and the end of the project: see I1 and I2.

## Findings

### Critical

None.

### Important

**I1 — Snapping outside the grid's span jumps any distance** (`crates/ui-kit/src/timeline/grid.rs:199-207`, `:229-239`).
Take 30 s of intro silence. The tracker trims weak beats at both ends (`trim=True`), so the first beat is at 30 s.
`snap(0, …)` then returns 1 440 000, which is 30 s away (probe confirmed). A region created, moved or resized in the
intro or outro, or a loop drag there (Task 14), lands on the first or last beat. Inside the grid the displacement has a
natural limit: at most half a beat (≥ 12 px apart), or half a bar (≤ 7 × 12 / 2 = 42 px). So the missing *pixel*
tolerance is **not** a problem there. The spec (T13, section 5) only says "the nearest beat … no grid, no snapping"
and asks for no tolerance. The report is right that the brief asks for none either. But "no grid, no snapping" reads
naturally as covering the area *outside* the grid too. Recommended fix (cheap, in Task 12): snap only when `frame`
lies within the first beat − one median gap … the last beat + one median gap, and leave it unchanged otherwise. Add a
test `a_frame_far_outside_the_grid_is_not_snapped`. If the user wants the literal reading instead, record that
decision in the brief.

**I2 — A snapped Move can push the region past the project's end, and the command is then refused**
(`grid.rs:270-273`, clamp at `:238`). `Drag::update` clamps a move to `total − len` (`regions.rs` Body arm).
`snap_outcome` then snaps the start to the nearest beat, which can be *later*. The clamp in `snap` only keeps the
*start* ≤ `total`. Probe: total 11 040 000, region length 100 000, move start `total − 100 000` → snapped start
10 944 000, end 11 044 000 > total. `Project::move_region` → `check_inside` fails, so a region dragged flush to the end
with snapping on produces a refused `MoveRegion` (an error) instead of a move. `DragOutcome::Move` carries no length,
so `snap_outcome` cannot fix this on its own. Either give `snap_outcome` the grabbed span (or its length) and use the
nearest line that keeps the region inside, or have Task 14 clamp `start.min(total − len)` after snapping and test it.
Either way, write it into the Task 12/14 briefs so it isn't lost.

### Minor

**M1 — `a_snap_never_leaves_the_project` does not test the clamp** (`grid.rs:569-577`). 99 000 snaps to the beat at
96 000, so the clamp never engages. Mutant "clamp removed" **survives**. Use beats at 90 000 and 101 000 with total
100 000.

**M2 — Surviving mutants with no test:**
- `b.frame <= end` → `< end` (`:55`): a beat exactly on the right edge is dropped and nothing notices. Add an edge test
  like the probe's (beats at px 0 and px = width).
- The `Resize` "never empty" guard removed (`:259`).
- `BAR_SEARCH_LIMIT` = 2 (`:16`, `:209-224`).
- The ±1 neighbourhood removed (`:59-63`). The doc claim "a single visible beat still has a gap" is untested.
- `in_view` reduced to `is_finite` (`:114-116`). It is effectively redundant after `visible_range`, apart from a
  sub-pixel rounding case.
- `>= SNAP_BEAT_PX` → `>` (`:233`): boundary not pinned.

**M3 — The perf test cannot detect an O(n) scan** (`grid.rs:526-546`). A mutant replacing `visible_range` with a full
count over all 21 600 beats **survives**: 2 000 × O(n) is still far below 500 ms. Either drop the timing assertion and
count visited beats some other way (for example a test-only counter), or raise n / iterations so that O(n) clearly
fails. It is not flaky: it runs in ~ms even in debug.

**M4 — Per-call allocation on paths called every redraw and every pointer move** (`grid.rs:86-92`, `:95-101`).
`beat_spacing_px` and `bar_step` each `collect()` every visible beat's frame into a `Vec`. At fit zoom on a 3-hour grid
that is 2 × ~40 000 `u64` per `grid_lines` call. `snap_outcome` calls `snap` twice, so 2 more per mouse move during a
drag. `gaps_of` could take `&[GridBeat]` (plus a `bars_only` flag) and sample directly, allocating only the
≤ 1 024-gap vector. Cheap today (≈ tens of µs), so it is a flag for Task 13, not a blocker.

**M5 — `curve_points` / `median_y` scan the whole curve every call** (`curve.rs:12-21`, `:39`, `:56`). The report says so
too. It is one O(n) fold of 40 000 values per redraw. Acceptable. Task 13 could cache the range alongside `points`.

**M6 — Pickup and meter coverage.** The rename to `a_pickup_has_no_bar_line` is **correct**. Under T5/T11 and the
domain rule ("beats before [the downbeat] are a pickup in bar 0, bar −1 before a full pickup bar") together with
Task 14's `grid_beats` (`bar` only on beat 1), a partial pickup has no beat 1 in the grid. It therefore has no bar
line and no "0" label. The old name contradicted its own assertion. Still untested:
- A *full* pickup bar (the downbeat at beat 4) yields a strong line labelled `Some(0)`, which is the spec's "the
  pickup is 0". Bar 0 and negative bars are hidden once the step is ≥ 2, because steps are counted from bar 1.
- Any meter other than 4: the probe sweep shows 2..=7 work, but no committed test covers them.

Add one test each.

**M7 — Doc comment does not match the parameters** (`grid.rs:177`). It says "`beats[a]` or `beats[b]`", but the
parameters are `before` / `after`.

**M8 — A height < 4 px puts y at 2 px whatever the height** (`curve.rs:29-31`). For a height of 0 or 3 the point lies
on or below the lane's bottom. It is never NaN, which was the goal. Harmless at the fixed 28 px lane, so this is only
noted.

## Checked and fine

- **Visible-range search** (`partition_point` on `< first` / `<= end`, `.max(lo)`): off-by-one at both edges is correct,
  and so are a beat exactly on an edge, a grid entirely before or after the view, one beat and an empty grid.
  Unsorted input cannot panic: the slices stay in bounds, and duplicates or non-increasing beats are skipped in
  `grid_lines`.
- **Classification:** a kept bar is strong and labelled. A thinned bar falls back to a beat line only when beats are
  shown, which cannot happen at step > 1. Steps are powers of two counted from bar 1 (`wrapping_sub(1).rem_euclid`),
  safe for `i64::MIN`. The step is capped at 2⁴⁰ and is finite for infinite and tiny spacings.
- **`bar_labels`:** greedy spacing on top of the power-of-two step, so labels stay ≥ `min_label_px` apart even on an
  uneven grid (tested).
- **Snap:** Free and an empty grid leave the frame unchanged. Ties go to the earlier line (tested, mutant killed). The
  beat-or-bar choice uses the viewport's spacing, matching the drawn grid and T13. With no bar it falls back to beats.
  The result never goes past `total` (but see M1). `snap_outcome` keeps the dragged span when the snapped one would be
  empty (Create tested, Resize not: M2).
- **Curve:** min/max is a single pass with NaN/±inf dropped, the flat curve sits in the middle, one neighbour is kept
  on each side, a view between two points keeps both, and the median is clamped. All tested.
- **Interfaces:** match the brief exactly (`mod.rs` re-exports). The brief's correction note in the same commit follows
  the shared-constraints rule.
- **Naming and comment density:** in line with `regions.rs` / `ruler.rs` (short `///` on every item, module
  `//!` header).

## Mutants (22 run on a scratch copy; `cargo test --release -p infamous-ui-kit --no-default-features --lib timeline::`)

| Mutant | Result |
|---|---|
| left edge `<` → `<=` | killed |
| right edge `<=` → `<` | **survived** (M2) |
| tie → later | killed |
| bar/beat swap (dense → nearest beat) | killed |
| snap threshold `>=` → `>` | **survived** (M2) |
| NaN kept in range | killed |
| NaN points kept | killed |
| clamp past last frame removed | **survived** (M1) |
| label spacing check → 0 | killed |
| downbeat offset (`n` instead of `n−1`) | killed |
| beats always shown | killed |
| ±1 neighbourhood removed | **survived** (M2) |
| `in_view` reduced to finiteness | **survived** (M2) |
| duplicate skip removed | killed |
| full scan instead of binary search | **survived** (M3) |
| bar-step comparison doubled | killed |
| curve margin 2 → 3 | killed |
| curve right neighbour dropped | killed |
| Create empty guard removed | killed |
| Resize empty guard removed | **survived** (M2) |
| `BAR_SEARCH_LIMIT` = 2 | **survived** (M2) |
| median clamp removed | killed |

14 killed, 8 survived (all on minor paths, except that M1's survivor hides the "never past the end" claim).
