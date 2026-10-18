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
