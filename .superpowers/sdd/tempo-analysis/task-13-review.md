# Task 13 review — sub-project 6a (tempo analysis): ui-kit grid views

Diff `92412b8..43940a3` (worktree `ta-13`, commit 43940a3). Reviewed against the worktree brief
`task-13-grid-views.md`, shared-constraints, spec §5 / T6.

**Spec: ❌ — one gap (Finding 1, suspect dots dropped at the song's end). Everything else matches.**
**Quality: not approved.** One Important behaviour bug plus Important test gaps on TempoCurve
invalidation. Fixing them is small.

## Verified

- `cargo test --release -p infamous-ui-kit`: 365 lib + 12 theme_contract pass. `--no-default-features`: 228 pass.
- `mise run desktop-headless` is green. `cargo clippy -p infamous-desktop -p infamous-ui-kit --all-features --all-targets -D warnings` is clean (the desktop gui build compiles with the new arm and argument).
- 40k-beat perf test: 1.2 ms on this machine (the report said 1.47). It asserts nothing about timing, only the recompute counter, so it is not flaky.
- **Caching in BeatGridOverlay and Ruler is correct.** It uses nested `Binding`s: beats on the outside (one snapshot per change), viewport inside. Vizia's `binding_system` rebuilds in tree order and drops the stale inner binding (`is_alive`). A viewport change and a beats change each invalidate the cache, and the tests catch both (mutants M1, M18, M19 killed).
- **Pointer passthrough** is tested with a real control underneath (M2 killed).
- **Tokens:** `--ui-grid-bar`, `--ui-grid-beat` and `--ui-tempo` are in both token files, with the brief's values and tempo = accent. `theme_contract` catches a missing token or an unused one (M3a/M3b/M8/M8b killed). There are no literal colours.
- **The new curve helpers match the old full-scan code.** A property-style check ran 20 000 random curves (NaN, inf and flat values, random zoom/scroll, heights 28/0/3/NaN). `curve_points_in(curve_range)` equals the 92412b8 `curve_points`, and `median_y_in` equals the old `median_y`, bit for bit. `curve_y_at` matches a brute-force reference that interpolates between finite neighbours (17 957 queries).
- **RulerContext** is clamped through `frame_at`, and nothing is emitted for an empty project. A zero-width viewport cannot happen (`Viewport::new` floors the width at 1). The ruler had no a11y name or role in SP5 (`navigable(true)` only), so nothing regressed.
- **The desktop edits are minimal:** one `Err(())` arm with a doc line, and one `Signal::new(Vec::new())` argument.
- **Style matches `waveform.rs`.** Building the path in `draw` is the house pattern. The geometry is cached and only the path is built per draw, which is acceptable.

## Mutants (scratch copy; ui-kit lib + theme_contract)

| # | Mutant | Result |
|---|---|---|
| M1 | grid inner binding on `beats` instead of `viewport` (scroll/zoom not invalidating) | killed |
| M2 | `hoverable(true)` | killed |
| M3a/b | beat colour → bar token; tempo → accent | killed (unused-token check) |
| M3c | dots `--ui-warn` → `--ui-text-dim` | **survived** (expected: a token used elsewhere; draw untested) |
| M4a | bar-label gap 40 → 20 | killed |
| M4b | bar-label gap 40 → 60 | **survived** |
| M5/M5b | RulerContext unclamped; empty-project guard removed | killed |
| M6/M6b | curve neighbour off-by-one (left/right) | killed (Task 12 tests) |
| M7/M7b | dot radius 3; line width 1 | **survived** (draw not testable headlessly; accepted) |
| M8/M8b | dark `--ui-grid-bar` / light `--ui-tempo` missing | killed |
| M9 | TempoCurve viewport binding does not re-layout | **survived** |
| M10 | median label does not follow a curve change | **survived** |
| M11 | suspects binding does not re-layout | **survived** |
| M12 | curve binding does not re-layout | **survived** |
| M13 | `curve_y_at` without interpolation | killed |
| M14 | hover x not made relative to the lane bounds | **survived** |
| M15/M16 | median text format; median y ignored | **survived** |
| M17 | dot x-in-view filter dropped | **survived** |
| M18/M19 | grid / ruler beats snapshot stale | killed |
| M20 | half-pixel offset removed | survived (pixels untestable; accepted) |
| M21 | lane height constant 28 → 30 | killed |

## Findings

### Important

1. **Suspects after the curve's last point never get a dot.** `crates/ui-kit/src/gui/tempo_curve.rs:66` uses `curve_y_at(...)?`, and `crates/ui-kit/src/timeline/curve.rs:91-95` returns `None` past the last point. The domain curve (`BeatGrid::curve`) has one point per *non-overlapping* window of 4 intervals, placed at the window's first beat. Its last point is therefore `beats[4(k-1)]`, and the final 4–7 intervals lie beyond it. Task 15 feeds each suspect as "the frame of each suspect interval's first beat", so suspects in that tail are silently dropped. Tails are where suspects are most likely (ritardando, final chord, fade). A grid of 5–8 beats has a one-point curve, so no suspect between points can be drawn at all. The status bar's "N suspect beats" (Task 14) will then disagree with the lane. This misses spec §5 "suspect intervals as `--ui-warn` dots". **Fix:** clamp to the first/last finite point (hold its y), or let the view hold the end value. Add a view test with a suspect past the last curve point.
2. **TempoCurve's change-driven layout is untested.** `the_curve_follows_its_signals_and_the_hover_asks_the_host` (`tempo_curve.rs:293`) changes no signal. Its name claims more than it checks. M9 (viewport), M11 (suspects), M12 (curve) and M10 (median after a curve change) all survive. That is a stale-cache bug of exactly the kind the review is meant to catch, prevented today only by the code being right. **Fix:** after build, set the viewport (zoom), the curve, the suspects and the median, and assert `points()`, `dots()` and the median label (text and top) after each change. That needs a `#[cfg(test)]` median accessor.
3. **The hover's bounds offset is untested.** `tempo_curve.rs:157-162` subtracts the bounds, but the test lane sits at `x: 0` (`tempo_curve.rs:279`), so M14 survives. In the app the lane sits to the right of the track headers, so this subtraction is what makes the hover frame correct. **Fix:** give the lane `x: 100` in one hover test.

### Minor

4. **The median placement depends on binding order.** The second `curve` binding (`tempo_curve.rs:135`) reads `lane.range`, which the first `curve` binding sets. It is correct only because Vizia rebuilds bindings in tree (creation) order (`systems/binding.rs`), and nothing says so. Calling `place_median` inside the first curve binding removes the dependency and one binding.
5. **The hover label never flips at the right edge.** `tempo_curve.rs:167` always places it at `x + 12`. Over the last ~110 px of the lane, "bar 34: 126.2 BPM" overflows or is clipped. Flip it to `x - 12 - width` past `width - ~120`, or clamp `left` to `width - label_width`. It is cheap, and Task 15 cannot fix it from outside.
6. **The tempo curve can paint outside its lane.** The polyline keeps one off-view neighbour on each side, and that point's `px_of` can be thousands of px outside the lane when zoomed in. `tempo-curve` (`widgets.css:396`) sets no `overflow: hidden`, so the line (and the hover label of 5) can paint over whatever is left or right of the lane (track headers). Add `overflow: hidden` to the rule, or clip in `draw`.
7. **The hover text goes stale on wheel scroll/zoom.** It is recomputed only on `MouseMove`, so a wheel scroll or zoom under a resting pointer leaves the old bar/BPM showing until the pointer moves. Re-run `show` from the viewport binding while the text is non-empty, or accept and document this.
8. **A one-point curve draws nothing.** `tempo_curve.rs:208` issues only `move_to`, so a 5–8-beat grid shows only the median label. Draw a short flat segment across the view, or a dot.
9. **The half-pixel offset is only right for odd stroke widths.** `beat_grid.rs:71`/`:78`: `floor() + 0.5` with width `scale.max(1.0)` is crisp at scale 1. At scale 2 a 2 px stroke centred on .5 straddles three columns, blurred if AA is ever on. At 1.5 the width alternates. Use `+ 0.5` only when `round(width)` is odd, or snap the width to whole physical px.
10. **Two survivors at the boundaries.** The bar-label gap survives 40 → 60 (M4b), and the dot x filter survives removal (M17). The ruler test grid has 15.6 px bars, so steps 2 and 4 bracket the window 31–62 px. A second assertion at a zoom where 40 vs 60 picks a different step would pin the 40. A suspect inside the curve's span but outside the view would pin the filter.
11. **Test instrumentation lives in production.** `computed: Rc<Cell<u32>>` with `#[allow(dead_code)]` (`beat_grid.rs:23`) is incremented in production code. This mirrors the ruler's `labels` field, so it is accepted as house style. It could be `#[cfg(test)]`-gated if the field and the increment were both gated.
12. **`LANE_HEIGHT` is defined twice.** `tempo_curve.rs:21` duplicates the CSS `height: 28px`. The geometry uses the constant, not `bounds.h`. If a host's stylesheet ever overrides the height, the curve stops matching the lane. Add a doc line saying the CSS rule and the constant must agree, or derive the height from bounds at draw time (the waveform does `bounds.h / scale`).

## Not findings

- Task text changes in the worktree brief are consistent with the code: Bindings, not polling; the `_in` API; MouseOut/MouseLeave; the empty-project right-click.
- Cloning the 40k-beat `Signal<Vec<GridBeat>>` once per beats change is fine. `draw` makes no allocation beyond the `PathBuilder`s, which is the house style.
- The desktop `compressor` test failures in a fresh worktree are environmental: the plugin-scan helper binary is not yet built.
