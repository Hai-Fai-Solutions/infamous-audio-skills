//! Command-line options of the gallery.

use infamous_ui_kit::theme::ThemeId;

/// What the user asked for on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The theme the window starts in.
    pub theme: ThemeId,
    /// Close the window after this many seconds (for CI); `None` runs until closed.
    pub close_after_seconds: Option<u64>,
}

impl Options {
    /// Parses `--light` and `--smoke-test` (close after 2 s) / `--seconds N`; unknown arguments are ignored.
    pub fn parse(args: &[String]) -> Self {
        let mut options = Self {
            theme: ThemeId::Dark,
            close_after_seconds: None,
        };
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--light" => options.theme = ThemeId::Light,
                "--smoke-test" => options.close_after_seconds = Some(2),
                "--seconds" => {
                    options.close_after_seconds = iter.next().and_then(|n| n.parse().ok());
                }
                _ => {}
            }
        }
        options
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Options {
        let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        Options::parse(&owned)
    }

    #[test]
    fn no_arguments_means_dark_and_no_timeout() {
        assert_eq!(
            parse(&[]),
            Options {
                theme: ThemeId::Dark,
                close_after_seconds: None
            }
        );
    }

    #[test]
    fn light_and_smoke_test_are_recognised() {
        let options = parse(&["--light", "--smoke-test"]);
        assert_eq!(options.theme, ThemeId::Light);
        assert_eq!(options.close_after_seconds, Some(2));
    }

    #[test]
    fn seconds_takes_a_number_and_ignores_garbage() {
        assert_eq!(parse(&["--seconds", "7"]).close_after_seconds, Some(7));
        assert_eq!(parse(&["--seconds", "soon"]).close_after_seconds, None);
        assert_eq!(parse(&["--bogus"]).close_after_seconds, None);
    }
}
