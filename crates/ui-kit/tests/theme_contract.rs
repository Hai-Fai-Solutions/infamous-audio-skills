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
    let css = widgets_css();
    for (number, line) in css.lines().enumerate() {
        let code = line.split("/*").next().unwrap_or("");
        let literal = code.contains('#')
            || code.contains("rgb(")
            || code.contains("rgba(")
            || code.contains("hsl(")
            || code.contains("oklch(");
        assert!(!literal, "line {} has a literal colour: {line}", number + 1);
    }
}
