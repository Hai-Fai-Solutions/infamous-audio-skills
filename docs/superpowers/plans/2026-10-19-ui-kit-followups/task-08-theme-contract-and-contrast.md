# Task 8 — M6, M7: a theme contract that bites, and contrast that passes

> Task 8 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** Tasks 5, 6, 7 · **Shared files:** `assets/themes/widgets.css` (**C**, first edit — Task 13 follows), `tests/theme_contract.rs`
> **Gates:** Tasks 13, 14–16 (the class cross-check constrains their renames)

**The gaps.** (M6) Mutations that survived: `color: grey;` in `widgets.css` passes all 6 contract tests (the
keyword list has 17 names and omits `grey`, `orange`, `cyan`, …; the functional list omits `hwb(`, `lab(`,
`lch(`, `oklab(`, `color(`, `currentcolor`); renaming `.ui-theme-light` to `.ui-theme-lite` in
`tokens-light.css` passes the headless contract (X6a) and only a gui test catches it; renaming a rule's class so
it never matches a view (`.ui-togglee:checked`, X10) passes everything. `strip_comments` exists three times.
(M7) Contrast, computed from the token hexes: dark — text on accent (`.ui-toggle:checked`,
`.ui-selector-segment:checked`) 2.11:1, text on warn (`.ui-toggle.bypass:checked`) 1.65:1; light — text on
accent 3.71, on warn 4.23, accent status text on surface 4.17 (13 px). Text pairs need ≥ 4.5:1.

**Files:**
- Modify: `crates/ui-kit/tests/theme_contract.rs`, `crates/ui-kit/src/theme/mod.rs`
- Modify: `crates/ui-kit/assets/themes/tokens-dark.css`, `tokens-light.css`, `widgets.css`

**Interfaces (Produces):**

```rust
// theme/mod.rs
pub fn strip_comments(css: &str) -> String;                          // the one copy
pub fn contrast_ratio(a_hex: &str, b_hex: &str) -> Option<f32>;      // WCAG relative-luminance ratio, #rgb/#rrggbb
pub fn token_value<'a>(theme_css: &'a str, token: &str) -> Option<&'a str>;
```

New tokens in both token files: `--ui-on-accent`, `--ui-on-warn` (text colour on accent/warn fills), and — only
if needed to pass — `--ui-accent-text` (accent used as small text on a surface). Pick values that reach ≥ 4.5:1;
keep the existing accent/warn fill colours unless a pair cannot pass any other way, and **report the final
hexes** (a design change the user may want to see).

- [ ] **Step 1: Write the failing tests** in `theme_contract.rs` (and unit tests for the helpers in `theme/mod.rs`)

```rust
#[test] fn contrast_ratio_of_black_on_white_is_21() {}              // helper sanity, plus a known mid pair
#[test] fn colour_properties_may_only_use_tokens_or_neutral_keywords() {
    // allow-list: var(--ui-*), inherit, none, transparent, and the border keywords solid|dashed|dotted|auto;
    // for shorthands (border, background, outline, box-shadow) every token of the value is checked.
    // Properties: color, background, background-color, border, border-color, outline, outline-color, fill, stroke, box-shadow, caret-color.
}
#[test] fn each_token_file_declares_exactly_its_own_scope() { /* the only selector is `.` + ThemeId::class() */ }
#[test] fn every_ui_class_selector_is_set_by_a_view_and_every_view_class_has_a_rule() {
    // collect `.class("…")` / `.toggle_class("…"` literals from src/gui/*.rs (include_str! of each file, comments stripped);
    // collect `.ui-…` class selectors from widgets.css (pseudo-classes stripped);
    // compare both ways with two small, commented allow-lists: selectors styled for classes set elsewhere (root theme classes,
    // `ui-surface`) and view classes with no v1 rule (`stepped`, documented in dial.rs).
}
#[test] fn text_pairs_meet_wcag_aa() {
    // for each theme: text/surface, text/panel, dim/panel, on-accent/accent, on-warn/warn, accent-text/surface ≥ 4.5
}
```

Add a small self-test of the allow-list scanner with a literal-colour fixture string (`color: grey;` must be
rejected, `color: var(--ui-text);` accepted) so the scanner itself cannot rot.

- [ ] **Step 2: Run — expect FAIL**: the new tests fail on today's CSS (`text_pairs_meet_wcag_aa` on the
quoted pairs; the cross-check on any drift it finds — list what it finds in your report; fix real drift in
`widgets.css` or a view's class literal only if it is a one-word typo, otherwise report it).

- [ ] **Step 3: Implement** the helpers, the token values and the three rule changes in `widgets.css`
(`.ui-toggle:checked`, `.ui-selector-segment:checked`, `.ui-toggle.bypass:checked` use `--ui-on-accent` /
`--ui-on-warn`; status text uses `--ui-accent-text` if introduced). Replace the three `strip_comments` copies.

- [ ] **Step 4: Gates**: `cargo test -p infamous-ui-kit` and `--no-default-features` (the contract runs
headless), clippy, `cargo doc`.

- [ ] **Step 5: Mutation checks** (restore each from a backup): (a) `color: grey;` into `widgets.css` → the
allow-list test fails (X5). (b) rename `.ui-theme-light` in `tokens-light.css` → the scope test fails headless
(X6a). (c) `.ui-toggle:checked` → `.ui-togglee:checked` → the cross-check fails (X10). (d) set
`--ui-on-warn` to the warn colour → the contrast test fails.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit
git commit -m "test(ui-kit): a theme contract that rejects literal colours, drifted classes and low contrast (review M6, M7)"
```
