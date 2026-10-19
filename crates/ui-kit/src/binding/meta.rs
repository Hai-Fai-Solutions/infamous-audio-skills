//! What a widget needs to know about a parameter.

use crate::value::{Normalized, RangeError, Steps, ValueFormat, ValueRange};

/// The kind of control a parameter wants.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamKind {
    /// Any value in the range.
    Continuous,
    /// One of a fixed list of plain values.
    Stepped(Steps),
    /// Off (0) or on (1).
    Toggle,
    /// One of several named options; the plain value is the option index.
    Choice(Vec<String>),
}

/// Static description of a parameter, copied out of the host or the application model.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamMeta {
    /// Stable id, used in logs and by bindings.
    pub id: String,
    /// Name shown as the caption or title.
    pub name: String,
    /// The control kind.
    pub kind: ParamKind,
    /// Plain-value range and scale.
    pub range: ValueRange,
    /// Plain value restored by a double click.
    pub default_plain: f32,
    /// How plain values are shown.
    pub format: ValueFormat,
}

impl ParamMeta {
    /// A continuous parameter.
    pub fn continuous(
        id: &str,
        name: &str,
        range: ValueRange,
        default_plain: f32,
        format: ValueFormat,
    ) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: ParamKind::Continuous,
            range,
            default_plain,
            format,
        }
    }

    /// A parameter that takes one of `steps`; the range spans the first to the last step.
    pub fn stepped(
        id: &str,
        name: &str,
        steps: Steps,
        default_plain: f32,
        format: ValueFormat,
    ) -> Result<Self, RangeError> {
        let values = steps.values();
        let range = ValueRange::linear(values[0], values[values.len() - 1])?;
        Ok(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: ParamKind::Stepped(steps),
            range,
            default_plain,
            format,
        })
    }

    /// An on/off parameter.
    pub fn toggle(id: &str, name: &str, default_on: bool) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: ParamKind::Toggle,
            range: ValueRange::UNIT,
            default_plain: if default_on { 1.0 } else { 0.0 },
            format: ValueFormat::Number {
                precision: 0,
                suffix: String::new(),
            },
        }
    }

    /// A choice between at least two named options.
    pub fn choice(
        id: &str,
        name: &str,
        options: Vec<String>,
        default_index: usize,
    ) -> Result<Self, RangeError> {
        let range = ValueRange::linear(0.0, options.len().saturating_sub(1) as f32)?;
        let default_plain = default_index.min(options.len() - 1) as f32;
        Ok(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: ParamKind::Choice(options),
            range,
            default_plain,
            format: ValueFormat::Number {
                precision: 0,
                suffix: String::new(),
            },
        })
    }

    /// The default value as a normalised position.
    pub fn default_normalized(&self) -> Normalized {
        self.range.to_normalized(self.default_plain)
    }

    /// The plain value at `position`, shown with this parameter's format.
    ///
    /// `position` is a value-space normalised position: feed it `self.range.to_normalized(plain)`,
    /// not `Steps::position(i)` — for uneven steps the two differ.
    pub fn display(&self, position: Normalized) -> String {
        self.format.format(self.range.to_plain(position))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_continuous_parameter_defaults_to_its_normalised_default() {
        let range = ValueRange::linear(-60.0, 0.0).unwrap();
        let meta = ParamMeta::continuous(
            "threshold",
            "Threshold",
            range,
            -30.0,
            ValueFormat::Db { precision: 1 },
        );
        assert_eq!(meta.default_normalized().get(), 0.5);
        assert_eq!(meta.display(Normalized::new(0.5)), "-30.0 dB");
    }

    #[test]
    fn a_stepped_parameter_spans_its_first_to_last_step() {
        let steps = Steps::new([1.0, 3.0, 7.0, 10.0]).unwrap();
        let meta = ParamMeta::stepped(
            "gr",
            "Reduction",
            steps,
            3.0,
            ValueFormat::Db { precision: 0 },
        )
        .unwrap();
        assert_eq!(meta.range.min(), 1.0);
        assert_eq!(meta.range.max(), 10.0);
        assert!((meta.default_normalized().get() - 2.0 / 9.0).abs() < 1e-6);
    }

    #[test]
    fn a_toggle_is_normalised_zero_or_one() {
        assert_eq!(
            ParamMeta::toggle("bypass", "Bypass", true)
                .default_normalized()
                .get(),
            1.0
        );
        assert_eq!(
            ParamMeta::toggle("bypass", "Bypass", false)
                .default_normalized()
                .get(),
            0.0
        );
    }

    #[test]
    fn a_choice_needs_two_options_and_maps_the_index() {
        let options = vec!["Off".to_owned(), "Drums".to_owned(), "Bass".to_owned()];
        let meta = ParamMeta::choice("preset", "Preset", options, 1).unwrap();
        assert_eq!(meta.default_normalized().get(), 0.5);
        assert!(ParamMeta::choice("p", "P", vec!["Only".to_owned()], 0).is_err());
    }
}
