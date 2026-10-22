//! The CSS contract of decision U13: tokens are complete and widget CSS has no literal colours.

use infamous_ui_kit::theme::{
    ThemeId, contrast_ratio, defined_tokens, strip_comments, token_value, used_tokens, widgets_css,
};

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
fn every_defined_token_is_used_by_the_widgets() {
    // "Used" means used by `widgets.css` — a composition root's own `user_css` does not count;
    // `both_themes_define_the_same_tokens` guarantees both themes define the same set, so the
    // Dark pass below covers every theme's definitions.
    let used = used_tokens(widgets_css());
    for token in defined_tokens(ThemeId::Dark.tokens()) {
        assert!(used.contains(&token), "{token} is defined but never used");
    }
}

#[test]
fn widget_css_contains_no_literal_colours() {
    for (number, line) in strip_comments(widgets_css()).lines().enumerate() {
        assert!(
            !has_literal_colour(line),
            "line {} has a literal colour: {line}",
            number + 1
        );
    }
}

/// Whether one comment-stripped line carries a literal colour in any form the contract tracks:
/// a hex `#…`, a functional colour (`rgb(`, `rgba(`, `hsl(`, `hsla(`, `oklch(`, `color-mix(`),
/// or a keyword colour as a whole word (see [`NAMED_COLOURS`]).
fn has_literal_colour(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains('#')
        || lower.contains("rgb(")
        || lower.contains("rgba(")
        || lower.contains("hsl(")
        || lower.contains("hsla(")
        || lower.contains("oklch(")
        || lower.contains("color-mix(")
        || keyword_runs(line).any(|run| NAMED_COLOURS.contains(&run.as_str()))
}

#[test]
fn other_colour_forms_are_caught() {
    // Each form the hex/functional scan alone would miss.
    assert!(detects(".x { color: white; }"));
    assert!(detects(".x { color: hsla(0, 0%, 100%, 0.5); }"));
    assert!(detects(
        ".x { color: color-mix(in srgb, var(--ui-accent), var(--ui-panel)); }"
    ));
    assert!(detects(".x { background: transparent; }"));
    // Word boundary: a colour keyword inside a class name is an identifier, not a literal.
    assert!(!detects(
        ".white-panel { background-color: var(--ui-surface); }"
    ));
    assert!(!detects(".transparent-panel { color: var(--ui-text); }"));
}

fn detects(css: &str) -> bool {
    strip_comments(css).lines().any(has_literal_colour)
}

/// The CSS keyword colours the contract treats as literals: the 16 basic named colours plus
/// `transparent`. The basic list is deliberate — obscure names (`LightGoldenrodYellow`) are out
/// of scope; the hex and functional checks are the teeth.
const NAMED_COLOURS: [&str; 17] = [
    "aqua",
    "black",
    "blue",
    "fuchsia",
    "gray",
    "green",
    "lime",
    "maroon",
    "navy",
    "olive",
    "purple",
    "red",
    "silver",
    "teal",
    "transparent",
    "white",
    "yellow",
];

/// The alphanumeric runs of `code`, lower-cased. `-` stays inside a run, so the word boundary
/// is CSS-shaped: a colour keyword glued to another word by a hyphen (`.white-panel`,
/// `transparent-panel`) is an identifier, not the colour, while `color: white;` is caught.
fn keyword_runs(code: &str) -> impl Iterator<Item = String> + '_ {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|run| !run.is_empty())
        .map(str::to_ascii_lowercase)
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
    strip_comments(css).lines().any(has_literal_colour)
}

#[test]
fn contrast_ratio_of_black_on_white_is_21() {
    // The helper's own sanity: the two WCAG anchors and a known mid pair.
    let black_on_white = contrast_ratio("#000000", "#ffffff").unwrap_or(0.0);
    assert!(
        (black_on_white - 21.0).abs() < 0.01,
        "black on white is {black_on_white}, expected 21"
    );
    let mid = contrast_ratio("#777777", "#ffffff").unwrap_or(0.0);
    assert!(
        (mid - 4.48).abs() < 0.01,
        "#777777 on white is {mid}, expected 4.48"
    );
    assert_eq!(contrast_ratio("#12345", "#ffffff"), None);
}

#[test]
fn colour_properties_may_only_use_tokens_or_neutral_keywords() {
    let violations = colour_violations(widgets_css());
    assert!(
        violations.is_empty(),
        "widgets.css colours outside the allow-list: {violations:?}"
    );
}

#[test]
fn the_allow_list_scanner_rejects_literal_colours() {
    // The scanner itself must not rot: the fixture forms it must catch and must not.
    assert_eq!(colour_violations(".x { color: grey; }").len(), 1);
    assert!(colour_violations(".x { color: var(--ui-text); }").is_empty());
    // Shorthands check every token of the value.
    assert_eq!(colour_violations(".x { border: 2px solid grey; }").len(), 1);
    assert!(colour_violations(".x { border: 2px solid var(--ui-tick); }").is_empty());
    // Word boundary: a colour keyword glued into an identifier is not a colour token.
    assert!(colour_violations(".x { color: var(--ui-grey-text); }").is_empty());
}

/// The properties whose values are colours (or start with a colour).
const COLOUR_PROPERTIES: [&str; 11] = [
    "color",
    "background",
    "background-color",
    "border",
    "border-color",
    "outline",
    "outline-color",
    "fill",
    "stroke",
    "box-shadow",
    "caret-color",
];

/// The value words that may stand where a colour is expected: a token, or a neutral keyword
/// (inheritance, no paint, border styles). Anything else — a bare keyword (`grey`), a
/// functional colour (`rgb(…)`), a hex (`#fff`) — is a literal.
const NEUTRAL_VALUE_KEYWORDS: [&str; 7] = [
    "auto",
    "dashed",
    "dotted",
    "inherit",
    "none",
    "solid",
    "transparent",
];

fn allowed_colour_token(token: &str) -> bool {
    if let Some(inner) = token.strip_prefix("var(") {
        return token.ends_with(")") && inner.trim_start().starts_with("--ui-");
    }
    match token.chars().next() {
        // Lengths and numbers are not colours; they pass through.
        Some(c) if c.is_ascii_digit() || c == '+' || c == '-' || c == '.' => true,
        Some(c) if c.is_ascii_alphabetic() => {
            NEUTRAL_VALUE_KEYWORDS.contains(&token.to_ascii_lowercase().as_str())
        }
        _ => false,
    }
}

/// The `(property, value)` declarations of a stylesheet, comments stripped; only the text
/// inside `{ … }` blocks is read, so selectors and their pseudo-classes never count.
fn declarations(css: &str) -> Vec<(String, String)> {
    let code = strip_comments(css);
    let mut found = Vec::new();
    for (index, block) in code.split('{').enumerate() {
        if index == 0 {
            continue;
        }
        let body = if let Some(end) = block.find('}') {
            &block[..end]
        } else {
            block
        };
        for declaration in body.split(';') {
            if let Some((property, value)) = declaration.split_once(':') {
                found.push((
                    property.trim().to_ascii_lowercase(),
                    value.trim().to_owned(),
                ));
            }
        }
    }
    found
}

/// The words of a declaration value, with `var(…)` kept whole.
fn value_tokens(value: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = value.trim_start();
    while !rest.is_empty() {
        if rest.starts_with("var(") {
            let end = rest.find(')').unwrap_or(rest.len());
            found.push(rest[..end + 1].to_owned());
            rest = &rest[end + 1..];
        } else {
            let end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
            found.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
        rest = rest.trim_start();
    }
    found
}

/// The colour-property declarations of `css` that use anything outside the allow-list.
fn colour_violations(css: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (property, value) in declarations(css) {
        if COLOUR_PROPERTIES.contains(&property.as_str()) {
            for token in value_tokens(value.as_str()) {
                if !allowed_colour_token(token.as_str()) {
                    found.push("{property}: {value} uses the colour token {token}".to_owned());
                }
            }
        }
    }
    found
}

/// The class selectors of a stylesheet: every `.name` outside `{ … }` blocks. Pseudo-classes
/// (`:checked`, `:hover`) are not class selectors and never start with `.`, so they are not
/// collected; a decimal inside a declaration is outside the selector text and never counts.
fn class_selectors(css: &str) -> Vec<String> {
    let code = strip_comments(css);
    let mut selector_text = String::new();
    let mut in_block = false;
    for character in code.chars() {
        match character {
            '{' => in_block = true,
            '}' => in_block = false,
            _ if !in_block => selector_text.push(character),
            _ => {}
        }
    }
    let mut found = Vec::new();
    let mut rest = selector_text.as_str();
    while let Some(dot) = rest.find('.') {
        let tail = &rest[dot + 1..];
        let length = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(tail.len());
        if length > 0 {
            found.push(tail[..length].to_owned());
        }
        rest = &tail[length..];
    }
    found.sort();
    found.dedup();
    found
}

#[test]
fn each_token_file_declares_exactly_its_own_scope() {
    // The only selector in a token file is the theme's own class; a rename (`.ui-theme-lite`)
    // breaks the scope here, headless — no gui test is needed to see it (X6a).
    for id in ThemeId::ALL {
        assert_eq!(
            class_selectors(id.tokens()),
            vec![id.class()],
            "{} token file declares the wrong scopes",
            id.name(),
        );
    }
}

/// Classes `widgets.css` styles although no *code* in this crate sets them: the root theme classes
/// come from `ThemeId::class()` at the window root. `ui-surface` is not here — `gui::install` sets
/// it on the window root itself, so the view scan finds it like any other class. `inaudible` is
/// toggled by the *caller* (the desktop editor, Task 20) with `.toggle_class`, outside this crate;
/// the scan reads `gui/waveform.rs`'s doc comment too and so *does* pick up its
/// `.toggle_class("inaudible"` mention — the entry below is what keeps the contract honest if
/// that comment is ever reworded.
const STYLED_ELSEWHERE: [&str; 3] = ["ui-theme-dark", "ui-theme-light", "inaudible"];

/// View classes deliberately without a v1 rule; each is documented where the view sets it.
const NO_V1_RULE: [&str; 1] = ["stepped"];

/// The class names the views set: `.class("…")` and `.toggle_class("…"` string literals in
/// `src/gui/*.rs`. A file's `#[cfg(test)]` module is cut first: a test's probe class is not
/// part of the view contract.
fn view_classes() -> Vec<String> {
    let files = [
        include_str!("../src/gui/dial.rs"),
        include_str!("../src/gui/fonts.rs"),
        include_str!("../src/gui/layout.rs"),
        include_str!("../src/gui/meter.rs"),
        include_str!("../src/gui/mod.rs"),
        include_str!("../src/gui/panel.rs"),
        include_str!("../src/gui/playhead.rs"),
        include_str!("../src/gui/region_bar.rs"),
        include_str!("../src/gui/ruler.rs"),
        include_str!("../src/gui/selector.rs"),
        include_str!("../src/gui/slider.rs"),
        include_str!("../src/gui/sync.rs"),
        include_str!("../src/gui/testing.rs"),
        include_str!("../src/gui/theme.rs"),
        include_str!("../src/gui/text_field.rs"),
        include_str!("../src/gui/timeline_event.rs"),
        include_str!("../src/gui/toggle.rs"),
        include_str!("../src/gui/waveform.rs"),
    ];
    let mut found = Vec::new();
    for file in files {
        let code = strip_comments(if let Some(start) = file.find("#[cfg(test)]") {
            &file[..start]
        } else {
            file
        });
        for marker in [".class(\"", ".toggle_class(\""] {
            let mut rest = code.as_str();
            while let Some(at) = rest.find(marker) {
                let tail = &rest[at + marker.len()..];
                let end = tail.find('"').unwrap_or(tail.len());
                if end > 0 {
                    found.push(tail[..end].to_owned());
                }
                rest = &tail[end..];
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

#[test]
fn every_ui_class_selector_is_set_by_a_view_and_every_view_class_has_a_rule() {
    // The class names are the interface between the views and the stylesheet; drift in
    // either direction fails here (X10: `.ui-togglee:checked` is styled but set by no view).
    let styled = class_selectors(widgets_css());
    let set_by_views = view_classes();
    for selector in &styled {
        assert!(
            set_by_views.contains(selector) || STYLED_ELSEWHERE.contains(&selector.as_str()),
            "{selector} is styled by widgets.css but set by no view",
        );
    }
    for name in &set_by_views {
        assert!(
            styled.contains(name) || NO_V1_RULE.contains(&name.as_str()),
            "{name} is set by a view but widgets.css has no rule for it",
        );
    }
}

/// (foreground, background) token pairs that must clear WCAG AA (4.5:1) in every theme:
/// plain text, dimmed text, text on accent and warn fills, accent used as small text, and
/// the region-name foreground (`--ui-on-accent`) on each of the eight region fills.
const TEXT_PAIRS: [(&str, &str); 14] = [
    ("--ui-text", "--ui-surface"),
    ("--ui-text", "--ui-panel"),
    ("--ui-text-dim", "--ui-panel"),
    ("--ui-on-accent", "--ui-accent"),
    ("--ui-on-warn", "--ui-warn"),
    ("--ui-accent-text", "--ui-surface"),
    ("--ui-on-accent", "--ui-region-0"),
    ("--ui-on-accent", "--ui-region-1"),
    ("--ui-on-accent", "--ui-region-2"),
    ("--ui-on-accent", "--ui-region-3"),
    ("--ui-on-accent", "--ui-region-4"),
    ("--ui-on-accent", "--ui-region-5"),
    ("--ui-on-accent", "--ui-region-6"),
    ("--ui-on-accent", "--ui-region-7"),
];

#[test]
fn text_pairs_meet_wcag_aa() {
    // Contrast is computed from the token hexes, headless: a pair that fails here is
    // unreadable on every screen, not just in a screenshot.
    for id in ThemeId::ALL {
        for (foreground, background) in TEXT_PAIRS {
            let ratio = match (
                token_value(id.tokens(), foreground),
                token_value(id.tokens(), background),
            ) {
                (Some(a), Some(b)) => contrast_ratio(a, b).unwrap_or(0.0),
                _ => 0.0,
            };
            assert!(
                ratio >= 4.5,
                "{}: {} on {} is {} — below 4.5:1",
                id.name(),
                foreground,
                background,
                ratio,
            );
        }
    }
}
