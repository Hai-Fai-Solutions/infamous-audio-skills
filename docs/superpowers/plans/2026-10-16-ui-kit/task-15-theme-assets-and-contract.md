# Task 15 — Theme tokens, `ThemeId` and the CSS contract tests

> This is Task 15 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 15: Theme tokens, `ThemeId` and the CSS contract tests

**Files:**
- Create: `crates/ui-kit/assets/themes/{tokens-dark.css,tokens-light.css,widgets.css}`,
  `crates/ui-kit/src/theme/mod.rs`, `crates/ui-kit/tests/theme_contract.rs`
- Modify: `crates/ui-kit/src/lib.rs`

**Interfaces:**
- Consumes: nothing.
- Produces (`infamous_ui_kit::theme`, pure data, no Vizia):

```rust
pub enum ThemeId { Dark, Light }                       // Debug, Clone, Copy, PartialEq, Eq, Hash
impl ThemeId {
    pub const ALL: [ThemeId; 2];
    pub fn name(self) -> &'static str;                 // "dark" / "light": settings value and the `ui.theme` log field
    pub fn parse(name: &str) -> Option<Self>;
    pub fn class(self) -> &'static str;                // "ui-theme-dark" / "ui-theme-light": the window-root class
    pub fn tokens(self) -> &'static str;               // the theme's CSS custom properties
}
pub fn widgets_css() -> &'static str;                  // the widget rules shared by both themes
pub fn defined_tokens(css: &str) -> Vec<String>;       // `--ui-*` names defined in `css`, sorted, unique
pub fn used_tokens(css: &str) -> Vec<String>;          // `--ui-*` names referenced through var(), sorted, unique
```

The CSS contract (decision U13), enforced by `tests/theme_contract.rs`: both theme files define
the same token names; every token `widgets.css` uses is defined by both themes; `widgets.css`
contains no literal colour (`#`, `rgb(`, `rgba(`, `hsl(`, `oklch(`). A fourth test (every defined
token is used) joins in Task 22, when the last widget rules exist. Tokens are colours only:
whether `var()` is accepted for lengths in Vizia 0.4.0 is unverified, so lengths are plain values
in `widgets.css`.

Why the tokens are class-scoped (`.ui-theme-dark { ... }`, not `:root`): Vizia's stylesheet list is
append-only, so a theme switch cannot remove a sheet; both token sets stay loaded and the window
root carries one class (Task 16 verifies that a widget's `var(--ui-surface)` follows the class).

- [ ] **Step 1: Write the failing tests**

Add `pub mod theme;` to `lib.rs` (between `model` and `value`).

`crates/ui-kit/tests/theme_contract.rs`:

```rust
//! The CSS contract of decision U13: tokens are complete and widget CSS has no literal colours.

use infamous_ui_kit::theme::{ThemeId, defined_tokens, used_tokens, widgets_css};

#[test]
fn both_themes_define_the_same_tokens() {
    let dark = defined_tokens(ThemeId::Dark.tokens());
    let light = defined_tokens(ThemeId::Light.tokens());
    assert!(!dark.is_empty());
    assert_eq!(dark, light);
}

#[test]
fn every_token_the_widgets_use_is_defined_by_every_theme() {
    let used = used_tokens(widgets_css());
    assert!(!used.is_empty());
    for id in ThemeId::ALL {
        let defined = defined_tokens(id.tokens());
        for token in &used {
            assert!(
                defined.contains(token),
                "{token} is used but not defined by {}",
                id.name()
            );
        }
    }
}

#[test]
fn widget_css_contains_no_literal_colours() {
    for (number, line) in stripped_code(widgets_css()).lines().enumerate() {
        let literal = line.contains('#')
            || line.contains("rgb(")
            || line.contains("rgba(")
            || line.contains("hsl(")
            || line.contains("oklch(");
        assert!(!literal, "line {} has a literal colour: {line}", number + 1);
    }
}

/// Strips `/* … */` comments across the whole stylesheet first, so a multi-line comment
/// (or a `#` quoted in prose) can never trip the contract spuriously. A comment with no
/// closer consumes the rest.
fn stripped_code(css: &str) -> String {
    let mut code = String::new();
    for (i, part) in css.split("/*").enumerate() {
        if i == 0 {
            code.push_str(part);
        } else if let Some(end) = part.find("*/") {
            // Re-join the text after the comment closes, so later code is scanned.
            code.push_str(&part[end + 2..]);
        }
    }
    code
}

#[test]
fn comment_handling_is_robust() {
    // A multi-line comment containing colour-looking prose must not trip the contract,
    // while a literal on a real line still must.
    let with_comment = "/* a #fff example\n   over two lines */\n.ui-x { color: var(--ui-text); }";
    assert!(!strips_and_detects(with_comment));
    let with_literal = "/* ok */\n.ui-x { color: #fff; }";
    assert!(strips_and_detects(with_literal));
}

fn strips_and_detects(css: &str) -> bool {
    let code = stripped_code(css);
    code.contains('#') || code.contains("rgb(") || code.contains("hsl(")
}
```

`crates/ui-kit/src/theme/mod.rs` (tests only for now):

```rust
//! The shipped themes as plain data: colour tokens per theme and the widget stylesheet.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_ids_round_trip_through_their_names() {
        for id in ThemeId::ALL {
            assert_eq!(ThemeId::parse(id.name()), Some(id));
        }
        assert_eq!(ThemeId::parse("sepia"), None);
    }

    #[test]
    fn token_scanning_separates_definitions_from_uses() {
        let css = ".ui-theme-dark { --ui-a: #fff; } .x { color: var(--ui-a); background-color: var(--ui-b); }";
        assert_eq!(defined_tokens(css), vec!["--ui-a"]);
        assert_eq!(used_tokens(css), vec!["--ui-a", "--ui-b"]);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features theme`
Expected: FAIL to compile: ``cannot find type `ThemeId` in this scope`` and
``cannot find function `defined_tokens` ``.

- [ ] **Step 3: Write the CSS**

`crates/ui-kit/assets/themes/tokens-dark.css`:

```css
/* ui-kit colour tokens: dark theme. Active while the window root has the class ui-theme-dark. */
.ui-theme-dark {
    --ui-surface: #1b1d21;
    --ui-panel: #25282e;
    --ui-text: #e6e8eb;
    --ui-text-dim: #8b919a;
    --ui-accent: #3ea6ff;
    --ui-accent-dim: #2a6fa8;
    --ui-warn: #f5a623;
    --ui-danger: #e5484d;
    --ui-track: #343841;
    --ui-tick: #5b616c;
    --ui-thumb: #e6e8eb;
    --ui-focus: #7cc4ff;
    --ui-meter-low: #3ecf8e;
    --ui-meter-mid: #f5d90a;
    --ui-meter-high: #e5484d;
}
```

`crates/ui-kit/assets/themes/tokens-light.css`:

```css
/* ui-kit colour tokens: light theme. Active while the window root has the class ui-theme-light. */
.ui-theme-light {
    --ui-surface: #f4f5f7;
    --ui-panel: #ffffff;
    --ui-text: #1b1d21;
    --ui-text-dim: #5f6670;
    --ui-accent: #0b78d0;
    --ui-accent-dim: #7fb5e6;
    --ui-warn: #b86e00;
    --ui-danger: #c62d33;
    --ui-track: #d5d8de;
    --ui-tick: #9aa1ab;
    --ui-thumb: #1b1d21;
    --ui-focus: #0b78d0;
    --ui-meter-low: #1a9d62;
    --ui-meter-mid: #b8a000;
    --ui-meter-high: #c62d33;
}
```

`crates/ui-kit/assets/themes/widgets.css` (only the base rule now; Tasks 17-22 append one section
each):

```css
/* ui-kit widget rules. Colours come only from the ui tokens; sizes are plain lengths. */

/* Base */
.ui-surface {
    background-color: var(--ui-surface);
    color: var(--ui-text);
}
```

- [ ] **Step 4: Implement**

Replace everything above `#[cfg(test)]` in `theme/mod.rs` with:

```rust
//! The shipped themes as plain data: colour tokens per theme and the widget stylesheet.

/// A shipped theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeId {
    /// Dark colours; the default.
    Dark,
    /// Light colours.
    Light,
}

impl ThemeId {
    /// All shipped themes.
    pub const ALL: [ThemeId; 2] = [ThemeId::Dark, ThemeId::Light];

    /// The id used in settings and logs (`ui.theme`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// Parses a settings value; `None` when unknown.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.name() == name)
    }

    /// The CSS class the window root carries while this theme is active.
    pub fn class(self) -> &'static str {
        match self {
            Self::Dark => "ui-theme-dark",
            Self::Light => "ui-theme-light",
        }
    }

    /// The CSS custom properties of this theme.
    pub fn tokens(self) -> &'static str {
        match self {
            Self::Dark => include_str!("../../assets/themes/tokens-dark.css"),
            Self::Light => include_str!("../../assets/themes/tokens-light.css"),
        }
    }
}

/// The widget rules shared by every theme.
pub fn widgets_css() -> &'static str {
    include_str!("../../assets/themes/widgets.css")
}

/// The names of all custom properties (`--ui-...`) *defined* in `css`.
pub fn defined_tokens(css: &str) -> Vec<String> {
    custom_properties(css, true)
}

/// The names of all custom properties referenced through `var(...)` in `css`.
pub fn used_tokens(css: &str) -> Vec<String> {
    custom_properties(css, false)
}

fn custom_properties(css: &str, definitions: bool) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = css;
    while let Some(start) = rest.find("--ui-") {
        let tail = &rest[start..];
        let length = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(tail.len());
        let name = &tail[..length];
        if name == "--ui-" {
            rest = &tail[length..];
            continue;
        }
        let after = tail[length..].trim_start();
        let is_definition = after.starts_with(':');
        if is_definition == definitions {
            found.push(name.to_owned());
        }
        rest = &tail[length..];
    }
    found.sort();
    found.dedup();
    found
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features`
Expected: PASS: 94 unit tests (92 + 2 theme) and 4 integration tests in `theme_contract`.

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run ui-kit-headless
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the dark and light colour tokens with a CSS contract test"
```

**Expected output:** `rs-check` green; one commit.
