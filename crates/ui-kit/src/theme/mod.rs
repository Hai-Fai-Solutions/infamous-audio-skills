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

/// The comment-free slices of `css`, in order: the text outside `/* … */` comments. A comment
/// with no closer consumes the rest. This is the one comment scanner the whole theme contract
/// shares — [`strip_comments`] and [`token_value`] are built on it.
fn comment_free(css: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    for (i, part) in css.split("/*").enumerate() {
        if i == 0 {
            parts.push(part);
        } else if let Some(end) = part.find("*/") {
            // Re-join the text after the comment closes, so later code is scanned.
            parts.push(&part[end + 2..]);
        }
    }
    parts
}

/// Strips `/* … */` comments across the whole stylesheet before scanning, so a commented-out
/// token is invisible to [`defined_tokens`] and [`used_tokens`]. A comment with no closer
/// consumes the rest — the same whole-string rule `tests/theme_contract.rs` applies.
pub fn strip_comments(css: &str) -> String {
    comment_free(css).join("")
}

/// The value `theme_css` assigns to `token` (e.g. `--ui-text`), or `None` when the file does
/// not define it. Comments are skipped and the value is trimmed; the result borrows from
/// `theme_css`.
pub fn token_value<'a>(theme_css: &'a str, token: &str) -> Option<&'a str> {
    for code in comment_free(theme_css) {
        let mut rest = code;
        while let Some(start) = rest.find(token) {
            let after_name = &rest[start + token.len()..];
            let prev_is_name = start > 0 && css_name_byte(rest.as_bytes()[start - 1]);
            let next_is_name =
                after_name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-');
            if !prev_is_name && !next_is_name {
                let value = after_name.trim_start();
                if let Some(assigned) = value.strip_prefix(':') {
                    let value = assigned.trim();
                    let end = value.find(';').unwrap_or(value.len());
                    return Some(value[..end].trim_end());
                }
            }
            rest = after_name;
        }
    }
    None
}

fn css_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-'
}

/// The WCAG relative-luminance contrast ratio of two hex colours (`#rgb` or `#rrggbb`,
/// case-insensitive): 1.0 for identical colours, 21.0 for black on white. `None` when either
/// argument is not a hex colour of those shapes.
pub fn contrast_ratio(a_hex: &str, b_hex: &str) -> Option<f32> {
    match (hex_channels(a_hex), hex_channels(b_hex)) {
        (Some(a), Some(b)) => {
            let (x, y) = (relative_luminance(a), relative_luminance(b));
            let (hi, lo) = if x >= y { (x, y) } else { (y, x) };
            Some((hi + 0.05) / (lo + 0.05))
        }
        (None, _) | (_, None) => None,
    }
}

/// The sRGB channels of a `#rgb` or `#rrggbb` hex colour as floats in 0..1.
fn hex_channels(hex: &str) -> Option<(f32, f32, f32)> {
    let digits = hex.strip_prefix('#')?;
    let pairs: [String; 3] = match digits.len() {
        3 => [
            digits[0..1].repeat(2),
            digits[1..2].repeat(2),
            digits[2..3].repeat(2),
        ],
        6 => [
            digits[0..2].to_owned(),
            digits[2..4].to_owned(),
            digits[4..6].to_owned(),
        ],
        _ => return None,
    };
    match pairs.map(|pair| hex_pair(&pair)) {
        [Some(r), Some(g), Some(b)] => Some((r, g, b)),
        [_, _, _] => None,
    }
}

/// One hex digit as its value.
fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// One `#rrggbb`-style pair as a float in 0..1.
fn hex_pair(pair: &str) -> Option<f32> {
    let bytes = pair.as_bytes();
    match (hex_digit(bytes[0]), hex_digit(bytes[1])) {
        (Some(high), Some(low)) => Some((high * 16 + low) as f32 / 255.0),
        _ => None,
    }
}

/// The WCAG relative luminance of an sRGB colour.
fn relative_luminance((r, g, b): (f32, f32, f32)) -> f32 {
    0.2126 * linearise(r) + 0.7152 * linearise(g) + 0.0722 * linearise(b)
}

/// One sRGB channel (0..1) linearised per the WCAG definition.
fn linearise(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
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

    #[test]
    fn token_values_are_read_back_from_a_token_file() {
        let css = ".ui-theme-dark { --ui-text: #e6e8eb; --ui-text-dim: #8b919a; }";
        assert_eq!(token_value(css, "--ui-text"), Some("#e6e8eb"));
        assert_eq!(token_value(css, "--ui-text-dim"), Some("#8b919a"));
        assert_eq!(token_value(css, "--ui-ghost"), None);
        // A commented-out definition is invisible; the real one after it is found.
        assert_eq!(
            token_value("/* --ui-a: #000000; */ .x { --ui-a: #ffffff; }", "--ui-a"),
            Some("#ffffff")
        );
    }

    #[test]
    fn contrast_ratio_matches_the_wcag_anchors() {
        let near = |got: f32, want: f32| (got - want).abs() < 0.02;
        assert!(near(
            contrast_ratio("#000000", "#ffffff").unwrap_or(0.0),
            21.0
        ));
        // A known mid pair: #777777 on white is the classic near-miss just under 4.5.
        assert!(near(
            contrast_ratio("#777777", "#ffffff").unwrap_or(0.0),
            4.48
        ));
        assert!(near(
            contrast_ratio("#e6e8eb", "#e6e8eb").unwrap_or(0.0),
            1.0
        ));
        // #rgb expands per channel; malformed inputs are None.
        assert!(near(contrast_ratio("#000", "#fff").unwrap_or(0.0), 21.0));
        assert_eq!(contrast_ratio("#12345", "#ffffff"), None);
        assert_eq!(contrast_ratio("red", "#ffffff"), None);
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
