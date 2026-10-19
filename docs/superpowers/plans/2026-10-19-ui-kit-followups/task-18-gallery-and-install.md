# Task 18 — M12, M6 (install), P2, P3, P6: gallery hardening, `install` returns `Result`

> Task 18 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Tasks 7, 13, 14, 17, 19 · **Can run in parallel with:** nothing (round 7) · **Shared files:** `apps/gallery/**` (**G**: owner), `gui/theme.rs`, `gui/fonts.rs`
> **Gates:** Task 21 · **Breaking change:** `install(..) -> Result<(), ThemeError>`

**The gaps.** (M12) `--seconds 0` parses to `Some(0)` and `CloseAfterTicks` returns early when `ticks_left == 0`
(`main.rs:57–60`), so the window never closes; `--seconds soon` silently means "run forever" (`options.rs:27`).
The close is counted in ticks, not wall-clock, so a stalled event loop stretches "2 s" indefinitely. The Linux
CI step is safe only because of the shell `timeout 60`. `ValueRange::…unwrap_or(ValueRange::UNIT)`
(`main.rs:87,95,…`) hides a broken range as a wrong-looking widget. No test builds the gallery's view tree.
(M6) `install` swallows a CSS error with `.ok()` (`theme.rs:22–26`). (P3) the root must carry class
`ui-surface` for font and background — easy to forget. (P2) `Inter-SemiBold.ttf` (420 KB) is embedded and
registered but `widgets.css` never sets a `font-weight`. (P6) `gui/theme.rs` tests use predictable
`temp_dir()/ui-kit-*-<pid>` paths and leak them on panic.

**Files:**
- Modify: `apps/gallery/src/main.rs`, `apps/gallery/src/options.rs`, `apps/gallery/Cargo.toml` (dev-dependency on `infamous-ui-kit` with feature `test-support`)
- Modify: `crates/ui-kit/src/gui/theme.rs`, `gui/fonts.rs`, `crates/ui-kit/Cargo.toml` (dev-dependency `tempfile`), `assets/fonts/` + `THIRD_PARTY.md` (only if SemiBold is dropped)

**Interfaces (Produces):**

```rust
// ui-kit gui/theme.rs
#[derive(Debug, thiserror::Error)] pub enum ThemeError { #[error("cannot read user css {path}: {source}")] Read { path: PathBuf, source: std::io::Error }, #[error("css rejected: {0}")] Css(String) }
pub fn install(cx: &mut Context, theme: ThemeId, user_css: Option<PathBuf>) -> Result<(), ThemeError>;   // also adds class `ui-surface` to the root
// gallery
pub enum OptionsError { BadSeconds(String), ZeroSeconds, MissingValue(&'static str) }
impl Options { pub fn parse(args: &[String]) -> Result<Options, OptionsError>; }
```

- [ ] **Step 1: Write the failing tests**

`options.rs`: `seconds_zero_is_an_error`, `seconds_that_is_not_a_number_is_an_error`, `seconds_without_a_value_is_an_error`,
`unknown_arguments_are_an_error` (the old "ignored" behaviour hid typos such as `--light` spelled wrong),
`a_valid_command_line_still_parses`.
`gui/theme.rs`: `install_reports_a_missing_user_css_file`, `install_reports_css_the_engine_rejects` (use the
engine's own rejection; if Vizia accepts any text, document that and assert only the read error),
`install_marks_the_root_as_a_surface`; port the existing path-based tests to `tempfile::TempDir` (P6).
Gallery (`main.rs` or a new `src/lib.rs` exposing `build_gallery(cx) -> Result<(), BuildError>` so it is testable —
add `lib.rs` only if needed): `the_gallery_view_tree_builds_in_both_themes` using the exported `Harness`
(Task 19's feature), `the_gallery_closes_after_its_deadline` (deterministic: the Task 7 `Ticker::after`
plus an `Instant` deadline checked on every tick; feed `harness.sync()` ticks and assert the close request).

- [ ] **Step 2: Run — expect FAIL** (compile, then the zero/NaN cases).

- [ ] **Step 3: Implement.**

1. `Options::parse` returns `Result`; `main` prints the error and exits with code 2.
2. Replace `CloseAfterTicks` by `Ticker::after(cx, duration, close)` **and** a wall-clock `Instant` deadline
   checked on every tick (whichever fires first closes the window).
3. Replace every `unwrap_or(ValueRange::UNIT)` by `?` into a `BuildError`; `main` exits 2 on it.
4. `install`: return errors, add the `ui-surface` class to the root, delete the gallery's manual class if any.
5. Fonts (P2): if no rule in `widgets.css` or any view asks for semi-bold, **remove** the SemiBold asset, its
   registration constant `SEMI_BOLD`, its `THIRD_PARTY.md` row and the hash test row; if one does, make the
   titles use it via CSS and say where. Default: remove. Record the binary-size change.
6. Show the new things in the gallery: a bipolar dial, a dial with `show_value(false)`, a `spacer` in a
   row, a meter with `with_range`. Use the `Ticker` for any periodic gallery work (**no** `add_timer`).

- [ ] **Step 4: Gates**: as Task 9, plus `cargo build -p infamous-gallery`, `cargo test -p infamous-gallery`,
and `cargo run -p infamous-gallery -- --seconds 0` exits 2 immediately (do not open a window; this fails at
argument parsing). Do **not** run the gallery on a display.

- [ ] **Step 5: Mutation checks:** accept `0` in `parse` → `seconds_zero_is_an_error` fails; make
`install` ignore the read error → `install_reports_a_missing_user_css_file` fails. Restore from copies.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit apps/gallery
git commit -m "feat(gallery)!: strict options, wall-clock close, errors instead of fallbacks; install reports failures (review M12, M6, P2, P3, P6)"
```
