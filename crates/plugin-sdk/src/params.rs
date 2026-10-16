//! Typed parameter builders: one look and one scale per kind of value.

use std::sync::Arc;

use infamous_units::{Db, Milliseconds};
use nice_plug::formatters;
use nice_plug::prelude::{FloatParam, FloatRange};

/// A level in dB on a linear scale, shown with one decimal.
pub fn db_param(name: &str, default: Db, range: (Db, Db)) -> FloatParam {
    FloatParam::new(
        name,
        default.0,
        FloatRange::Linear {
            min: range.0.0,
            max: range.1.0,
        },
    )
    .with_unit(" dB")
    .with_step_size(0.1)
}

/// A time in milliseconds on a scale that gives the short values more room.
pub fn milliseconds_param(
    name: &str,
    default: Milliseconds,
    range: (Milliseconds, Milliseconds),
) -> FloatParam {
    FloatParam::new(
        name,
        default.0,
        FloatRange::Skewed {
            min: range.0.0,
            max: range.1.0,
            factor: FloatRange::skew_factor(-2.0),
        },
    )
    .with_unit(" ms")
    .with_step_size(0.1)
}

/// A compression ratio, shown as `n:1`.
pub fn ratio_param(name: &str, default: f32, range: (f32, f32)) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min: range.0,
            max: range.1,
            factor: FloatRange::skew_factor(-1.0),
        },
    )
    .with_value_to_string(formatters::v2s_compression_ratio(1))
    .with_string_to_value(formatters::s2v_compression_ratio())
}

/// A share in percent, 0 to 100 by default, shown without decimals.
pub fn percent_param(name: &str, default: f32, range: (f32, f32)) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Linear {
            min: range.0,
            max: range.1,
        },
    )
    .with_unit(" %")
    .with_value_to_string(Arc::new(|value| format!("{value:.0}")))
    .with_step_size(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nice_plug::prelude::Param;

    #[test]
    fn db_parameters_map_linearly_and_show_the_unit() {
        let p = db_param("Threshold", Db(-24.0), (Db(-60.0), Db(0.0)));
        assert_eq!(p.default_plain_value(), -24.0);
        assert!((p.preview_normalized(-30.0) - 0.5).abs() < 1e-6);
        assert_eq!(
            p.normalized_value_to_string(p.preview_normalized(-30.0), true),
            "-30.0 dB"
        );
    }

    #[test]
    fn millisecond_parameters_give_the_short_values_more_room() {
        let p = milliseconds_param(
            "Attack",
            Milliseconds(10.0),
            (Milliseconds(0.1), Milliseconds(100.0)),
        );
        // Half of the control travel is far below half of the range.
        assert!(p.preview_plain(0.5) < 50.0);
        assert!((p.preview_plain(0.0) - 0.1).abs() < 1e-5);
        assert!((p.preview_plain(1.0) - 100.0).abs() < 1e-3);
    }

    #[test]
    fn ratio_parameters_round_trip_through_text() {
        let p = ratio_param("Ratio", 4.0, (1.0, 20.0));
        let text = p.normalized_value_to_string(p.default_normalized_value(), false);
        assert_eq!(text, "4.0:1");
        let back = p.string_to_normalized_value("4.0:1").unwrap();
        assert!((p.preview_plain(back) - 4.0).abs() < 0.01);
    }

    #[test]
    fn percent_parameters_show_whole_numbers() {
        let p = percent_param("Wet", 100.0, (0.0, 100.0));
        assert_eq!(p.normalized_value_to_string(0.5, true), "50 %");
        assert_eq!(p.default_plain_value(), 100.0);
    }
}
