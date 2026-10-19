//! Text for values: the live status of a slider, a dial caption and accessibility text.
//!
//! Formatting is fixed C locale: `.` as the decimal separator, English unit strings, one space
//! before the unit. Localisation is a non-goal (spec); do not "fix" this against a locale table —
//! the tests pin the exact strings.

/// How a plain value is shown.
#[derive(Debug, Clone, PartialEq)]
pub enum ValueFormat {
    /// Decibels, for example `-12.5 dB`.
    Db {
        /// Digits after the decimal point.
        precision: u8,
    },
    /// Hertz below 1000 with **zero** decimals, kilohertz (two decimals) from 1000.
    ///
    /// The zero-decimal rule means sub-1 Hz values render as `0 Hz`; a parameter that swings
    /// below 1 Hz (an LFO rate, for example) should use
    /// `Number { suffix: "Hz".into(), precision: 2 }` instead.
    Hz,
    /// Milliseconds, for example `10.0 ms`.
    Ms {
        /// Digits after the decimal point.
        precision: u8,
    },
    /// A percentage, for example `35 %`. Not clamped: callers supply a value in 0..100.
    Percent {
        /// Digits after the decimal point.
        precision: u8,
    },
    /// A compression ratio, for example `4.0:1`.
    Ratio {
        /// Digits after the decimal point.
        precision: u8,
    },
    /// A number with an optional unit suffix.
    Number {
        /// Digits after the decimal point.
        precision: u8,
        /// Text appended after a space; empty for none.
        suffix: String,
    },
}

impl ValueFormat {
    /// Formats `plain`: the value rounded to the variant's precision, the unit appended after one
    /// space. Inputs are expected to be finite; non-finite values render as `NaN`/`inf` text
    /// rather than panicking, and nothing is clamped.
    pub fn format(&self, plain: f32) -> String {
        match self {
            Self::Db { precision } => format!("{} dB", fixed(plain, *precision)),
            Self::Hz if plain.abs() >= 1000.0 => format!("{} kHz", fixed(plain / 1000.0, 2)),
            Self::Hz => format!("{} Hz", fixed(plain, 0)),
            Self::Ms { precision } => format!("{} ms", fixed(plain, *precision)),
            Self::Percent { precision } => format!("{} %", fixed(plain, *precision)),
            Self::Ratio { precision } => format!("{}:1", fixed(plain, *precision)),
            Self::Number { precision, suffix } if suffix.is_empty() => fixed(plain, *precision),
            Self::Number { precision, suffix } => format!("{} {suffix}", fixed(plain, *precision)),
        }
    }
}

/// Fixed-point text that never shows a negative zero.
fn fixed(value: f32, precision: u8) -> String {
    let text = format!("{value:.*}", usize::from(precision));
    match text.strip_prefix('-') {
        Some(rest) if rest.chars().all(|c| c == '0' || c == '.') => rest.to_owned(),
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibels_use_the_requested_precision() {
        assert_eq!(ValueFormat::Db { precision: 1 }.format(-12.54), "-12.5 dB");
        assert_eq!(ValueFormat::Db { precision: 0 }.format(10.0), "10 dB");
    }

    #[test]
    fn negative_zero_is_never_shown() {
        assert_eq!(ValueFormat::Db { precision: 1 }.format(-0.04), "0.0 dB");
        assert_eq!(ValueFormat::Db { precision: 1 }.format(-0.0), "0.0 dB");
    }

    #[test]
    fn hertz_switch_to_kilohertz_at_one_thousand() {
        assert_eq!(ValueFormat::Hz.format(440.0), "440 Hz");
        assert_eq!(ValueFormat::Hz.format(999.4), "999 Hz");
        assert_eq!(ValueFormat::Hz.format(1000.0), "1.00 kHz");
        assert_eq!(ValueFormat::Hz.format(12_500.0), "12.50 kHz");
        // Rounding happens after the threshold test: the boundary band renders rounded Hz.
        assert_eq!(ValueFormat::Hz.format(999.6), "1000 Hz");
        assert_eq!(ValueFormat::Hz.format(-1000.0), "-1.00 kHz");
    }

    #[test]
    fn time_percent_and_ratio() {
        assert_eq!(ValueFormat::Ms { precision: 1 }.format(10.0), "10.0 ms");
        assert_eq!(ValueFormat::Percent { precision: 0 }.format(35.4), "35 %");
        assert_eq!(ValueFormat::Ratio { precision: 1 }.format(4.0), "4.0:1");
    }

    #[test]
    fn numbers_take_an_optional_suffix() {
        let plain = ValueFormat::Number {
            precision: 2,
            suffix: String::new(),
        };
        let with_unit = ValueFormat::Number {
            precision: 0,
            suffix: "st".to_owned(),
        };
        assert_eq!(plain.format(0.125), "0.12");
        assert_eq!(with_unit.format(7.0), "7 st");
    }
}
