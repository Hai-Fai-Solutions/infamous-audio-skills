# Task 25 — Bundled fonts (decision U3)

> This is Task 25 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 25: Bundled fonts (decision U3)

**Files:**
- Create: `crates/ui-kit/assets/fonts/{Inter-Regular.ttf,Inter-SemiBold.ttf,LICENSE-OFL.txt}`,
  `crates/ui-kit/src/gui/fonts.rs`, `THIRD_PARTY.md` (if it does not exist)
- Modify: `crates/ui-kit/src/gui/mod.rs`, `crates/ui-kit/src/gui/theme.rs`,
  `crates/ui-kit/assets/themes/widgets.css`

**Interfaces:**
- Consumes: the `install` function (Task 16). **Skip this whole task** (and record "U3 declined" in
  the ledger) if the human declined bundling fonts: the UI then uses the system fonts named in the
  stylesheet fallback list, which is acceptable but looks different on Linux and macOS.
- Produces:

```rust
pub const REGULAR: &[u8];                     // Inter Regular, from assets/fonts
pub const SEMI_BOLD: &[u8];                   // Inter SemiBold
pub fn register(cx: &mut Context);            // cx.add_font_mem for both; called by `install`
```

and the stylesheet rule `.ui-surface { font-family: "Inter", ...fallbacks...; }`.

Why bundle: the same typeface on Linux and macOS gives the same text widths, so labels do not
overflow differently per platform. Inter is licensed under the SIL Open Font License 1.1: free to
bundle and redistribute with software, the licence text must travel with it, and the font may not be
sold on its own. `cargo deny` does not see font files, so this task records them by hand.

- [ ] **Step 1: Fetch Inter and check it**

Download the latest 4.x release archive from `https://github.com/rsms/inter/releases` (the file
`Inter-4.x.zip`; note the exact version) into a scratch directory outside the repository.

```bash
unzip -l Inter-4.*.zip | grep -E "Inter-(Regular|SemiBold)\.ttf|LICENSE"
```

Expected: static `Inter-Regular.ttf` and `Inter-SemiBold.ttf` (under `extras/ttf/` in the 4.x
layout) and `LICENSE.txt`. If the layout differs, find the static TrueType files; do not use the
variable font (it is large). Copy the three files into `crates/ui-kit/assets/fonts/`, naming the
licence `LICENSE-OFL.txt`.

```bash
ls -l crates/ui-kit/assets/fonts
sha256sum crates/ui-kit/assets/fonts/*.ttf
```

The repository's pre-commit hook rejects files above 500 kB. If a font is larger, **stop and ask**:
subsetting makes a modified font, and the OFL may attach naming conditions to modified versions
(read the "Reserved Font Name" line of `LICENSE-OFL.txt`); that is a licensing question for the
human, not a build detail.

- [ ] **Step 2: Write the failing test**

Add `mod fonts;` to `gui/mod.rs` (after `mod dial;`) and `pub use fonts::{REGULAR, SEMI_BOLD};`.

`crates/ui-kit/src/gui/fonts.rs` (test only for now):

```rust
//! The bundled typeface.

#[cfg(test)]
mod tests {
    use super::*;
    use vizia_core::vg;

    fn is_truetype(bytes: &[u8]) -> bool {
        bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) || bytes.starts_with(b"true")
    }

    #[test]
    fn both_weights_are_embedded_truetype_fonts() {
        assert!(is_truetype(REGULAR));
        assert!(is_truetype(SEMI_BOLD));
        assert!(REGULAR.len() > 20_000 && SEMI_BOLD.len() > 20_000);

        // `Context::add_font_mem` does `new_from_data(..).unwrap()`, so a body Skia cannot parse
        // panics the app at startup: parse both bytes exactly the way `register` will, then pin
        // the family the stylesheet asks for and each file's real weight, so a corrupted body or
        // a copy-pasted const cannot silently reintroduce the platform fonts.
        let mgr = vg::FontMgr::default();
        let regular = mgr
            .new_from_data(REGULAR, None)
            .expect("Inter-Regular.ttf must parse as a font");
        let semibold = mgr
            .new_from_data(SEMI_BOLD, None)
            .expect("Inter-SemiBold.ttf must parse as a font");

        assert_eq!(regular.family_name(), "Inter");
        assert_eq!(semibold.family_name(), "Inter");
        assert_eq!(
            regular.font_style().weight(),
            vg::font_style::Weight::NORMAL
        );
        assert_eq!(
            semibold.font_style().weight(),
            vg::font_style::Weight::SEMI_BOLD
        );
    }
}
```

Run: `cargo test -p infamous-ui-kit --lib gui::fonts`
Expected: FAIL to compile: ``cannot find value `REGULAR` in this scope``.

The magic/length assertions alone cannot see two consts pointing at the same file, a body
corrupted beyond 20 kB, or a font that is not Inter — so the test also parses both buffers with
`vizia_core::vg::FontMgr` (`vg` is `pub use skia_safe::*`, no new dependency) and pins
`family_name() == "Inter"` plus each weight's `font_style().weight()`. Parsing here is what makes
`add_font_mem`'s `.unwrap()` unreachable: vizia_core 0.4.0 panics at startup on an unparseable
font (`context/mod.rs:592`), it does not fall back.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `fonts.rs` with:

```rust
//! The bundled typeface: Inter (SIL Open Font License 1.1), embedded so every platform lays text
//! out with the same widths. The cost of that determinism is permanent: the two `include_bytes!`
//! add 831 384 bytes (≈812 KiB) to every `gui` build of this crate.

use vizia_core::prelude::*;

/// Inter Regular.
pub const REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
/// Inter SemiBold.
pub const SEMI_BOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");

/// Registers both weights with the context.
pub fn register(cx: &mut Context) {
    cx.add_font_mem(REGULAR);
    cx.add_font_mem(SEMI_BOLD);
}
```

In `gui/theme.rs`, at the top of `install`, add `super::fonts::register(cx);` as the first statement,
and extend `install`'s rustdoc first sentence so it no longer enumerates only rules/tokens/stylesheet:
`/// Adds the widget rules, both token sets and the optional user stylesheet, and registers the
/// bundled Inter weights, then activates \`theme\`.`

In `widgets.css`, replace the `/* Base */` rule with:

```css
/* Base */
.ui-surface {
    background-color: var(--ui-surface);
    color: var(--ui-text);
    font-family: "Inter", -apple-system, "Segoe UI", "Noto Sans", Helvetica, Arial, sans-serif;
}
```

- [ ] **Step 4: Verify**

```bash
cargo test -p infamous-ui-kit
cargo run -p infamous-gallery -- --seconds 3      # with a display: text is Inter, not the system font
```

Expected: the test passes (the contract tests still pass: a font family is not a colour).
A missing or corrupt font must never stop the UI from starting — and it can, because
`add_font_mem` unwraps `new_from_data` instead of falling back to the system fonts; the test in
Step 2 parses both files up front so a bad font can never reach that unwrap.

- [ ] **Step 5: Record the licence and commit**

`THIRD_PARTY.md` (create or append a section):

```markdown
## Inter

Inter Regular and Inter SemiBold, version <the version you downloaded>, copyright The Inter Project
Authors, SIL Open Font License 1.1. Files: `crates/ui-kit/assets/fonts/Inter-Regular.ttf`,
`Inter-SemiBold.ttf`; licence text: `crates/ui-kit/assets/fonts/LICENSE-OFL.txt`.
SHA-256: <the two hashes from Step 1>. Source: https://github.com/rsms/inter/releases
```

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit THIRD_PARTY.md
git commit -m "feat(ui-kit): bundle Inter Regular and SemiBold under the SIL OFL"
```

**Expected output:** `rs-check` green; one commit.
