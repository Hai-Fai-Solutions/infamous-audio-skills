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
