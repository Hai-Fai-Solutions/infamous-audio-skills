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
    for (number, line) in stripped_code(widgets_css()).lines().enumerate() {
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
    stripped_code(css).lines().any(has_literal_colour)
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
    stripped_code(css).lines().any(has_literal_colour)
}
