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
///
/// `/* … */` comments are stripped first, so a commented-out token counts as neither a
/// definition nor (through [`used_tokens`]) a use.
pub fn defined_tokens(css: &str) -> Vec<String> {
    custom_properties(css, true)
}

/// The names of all custom properties referenced through `var(...)` in `css`.
///
/// `/* … */` comments are stripped first, so a commented-out token counts as neither a use nor
/// (through [`defined_tokens`]) a definition.
pub fn used_tokens(css: &str) -> Vec<String> {
    custom_properties(css, false)
}

fn custom_properties(css: &str, definitions: bool) -> Vec<String> {
    let css = strip_comments(css);
    let mut found = Vec::new();
    let mut rest = css.as_str();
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

/// Strips `/* … */` comments across the whole stylesheet before scanning, so a commented-out
/// token is invisible to [`defined_tokens`] and [`used_tokens`]. A comment with no closer
/// consumes the rest — the same whole-string rule `tests/theme_contract.rs` applies.
fn strip_comments(css: &str) -> String {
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

    #[test]
    fn commented_out_tokens_are_neither_definitions_nor_uses() {
        // A commented-out token must not count anywhere: it would mask a deleted definition
        // in the parity contract or pad the uses list with a name nothing resolves.
        let css =
            "/* --ui-comment-only: #fff; var(--ui-comment-only) */\n.x { color: var(--ui-real); }";
        assert!(defined_tokens(css).is_empty());
        assert_eq!(used_tokens(css), vec!["--ui-real"]);
    }

    #[test]
    fn every_shipped_token_value_is_a_hex_colour() {
        // The parity contract compares names only; this closes the value side. A malformed hex
        // in any token would pass every other test and fail invisibly at runtime.
        for id in ThemeId::ALL {
            let file = match id {
                ThemeId::Dark => "tokens-dark.css",
                ThemeId::Light => "tokens-light.css",
            };
            let mut checked = 0;
            for line in strip_comments(id.tokens()).lines() {
                let Some((name, value)) = line.split_once(':') else {
                    continue;
                };
                let name = name.trim();
                if !name.starts_with("--ui-") {
                    continue;
                }
                let value = value.trim().trim_end_matches(';').trim();
                assert!(
                    is_hex_colour(value),
                    "{file}: {name} has the non-hex value {value:?}"
                );
                checked += 1;
            }
            assert!(checked > 0, "{file} defines no tokens");
        }
    }

    /// `#rgb`, `#rrggbb` or `#rrggbbaa`, case-insensitive — the hex-literal family the token
    /// files draw from (both currently ship `#rrggbb` only).
    fn is_hex_colour(value: &str) -> bool {
        let Some(hex) = value.strip_prefix('#') else {
            return false;
        };
        matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit())
    }
}
