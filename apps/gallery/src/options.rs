//! Command-line options of the gallery.

use infamous_ui_kit::theme::ThemeId;

/// Why a command line could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OptionsError {
    /// `--seconds` was given something that is not a number.
    #[error("--seconds needs a number, got {0:?}")]
    BadSeconds(String),
    /// `--seconds 0` asks for a window that never closes.
    #[error("--seconds 0 would never close the window")]
    ZeroSeconds,
    /// A flag that needs a value was given none.
    #[error("{0} needs a value")]
    MissingValue(&'static str),
    /// An argument the gallery does not know.
    #[error("unknown argument {0:?}")]
    UnknownArgument(String),
}

/// What the user asked for on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The theme the window starts in.
    pub theme: ThemeId,
    /// Close the window after this many seconds (for CI); `None` runs until closed.
    pub close_after_seconds: Option<u64>,
}

impl Options {
    /// Parses `--light`, `--smoke-test` (close after 2 s) and `--seconds N`.
    ///
    /// `args` are the arguments *after* the program name, and every one of them must be a
    /// flag the gallery knows or the value of one: an unknown argument is an error, so a
    /// typo (`--ligth`) is reported instead of quietly doing nothing.
    pub fn parse(args: &[String]) -> Result<Options, OptionsError> {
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
                    let value = iter.next().ok_or(OptionsError::MissingValue("--seconds"))?;
                    let seconds: u64 = value
                        .parse()
                        .map_err(|_| OptionsError::BadSeconds(value.clone()))?;
                    if seconds == 0 {
                        return Err(OptionsError::ZeroSeconds);
                    }
                    options.close_after_seconds = Some(seconds);
                }
                other => return Err(OptionsError::UnknownArgument(other.to_owned())),
            }
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, OptionsError> {
        let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        Options::parse(&owned)
    }

    #[test]
    fn no_arguments_means_dark_and_no_timeout() {
        assert_eq!(
            parse(&[]),
            Ok(Options {
                theme: ThemeId::Dark,
                close_after_seconds: None
            })
        );
    }

    #[test]
    fn light_and_smoke_test_are_recognised() {
        let options = parse(&["--light", "--smoke-test"]).expect("the command line parses");
        assert_eq!(options.theme, ThemeId::Light);
        assert_eq!(options.close_after_seconds, Some(2));
    }

    #[test]
    fn a_valid_command_line_still_parses() {
        let options = parse(&["--light", "--seconds", "7"]).expect("the command line parses");
        assert_eq!(
            options,
            Options {
                theme: ThemeId::Light,
                close_after_seconds: Some(7)
            }
        );
    }

    #[test]
    fn seconds_zero_is_an_error() {
        // `--seconds 0` used to parse to `Some(0)`, and the window then never closed.
        assert_eq!(parse(&["--seconds", "0"]), Err(OptionsError::ZeroSeconds));
    }

    #[test]
    fn seconds_that_is_not_a_number_is_an_error() {
        // `--seconds soon` used to mean "run forever".
        assert_eq!(
            parse(&["--seconds", "soon"]),
            Err(OptionsError::BadSeconds("soon".to_owned()))
        );
    }

    #[test]
    fn seconds_without_a_value_is_an_error() {
        assert_eq!(
            parse(&["--seconds"]),
            Err(OptionsError::MissingValue("--seconds"))
        );
    }

    #[test]
    fn unknown_arguments_are_an_error() {
        // A typo used to be ignored, so `--ligth` silently started the dark theme.
        assert_eq!(
            parse(&["--ligth"]),
            Err(OptionsError::UnknownArgument("--ligth".to_owned()))
        );
    }
}
