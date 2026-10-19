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

/// Something wrong with a [`ParamMeta`] the constructor was asked to build.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MetaError {
    /// The parameter id is empty.
    #[error("parameter id is empty")]
    EmptyId,
    /// The parameter name is empty.
    #[error("parameter name is empty")]
    EmptyName,
    /// The range is invalid.
    #[error("invalid range: {0}")]
    Range(#[from] RangeError),
    /// The default plain value is outside the range (or NaN).
    #[error("default {0} is outside the range")]
    DefaultOutsideRange(f32),
    /// The stepped values do not span the computed range.
    #[error("steps do not span the range")]
    StepsOutsideRange,
    /// A choice needs at least two options.
    #[error("a choice needs at least two options")]
    TooFewOptions,
    /// The default index is not a valid option.
    #[error("default index {0} is not an option")]
    DefaultIndex(usize),
}

/// Static description of a parameter, copied out of the host or the application model.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamMeta {
    id: String,
    name: String,
    kind: ParamKind,
    range: ValueRange,
    default_plain: f32,
    format: ValueFormat,
}

impl ParamMeta {
    /// Stable id, used in logs and by bindings.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Name shown as the caption or title.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The control kind.
    pub fn kind(&self) -> &ParamKind {
        &self.kind
    }

    /// Plain-value range and scale.
    pub fn range(&self) -> &ValueRange {
        &self.range
    }

    /// Plain value restored by a double click.
    pub fn default_plain(&self) -> f32 {
        self.default_plain
    }

    /// How plain values are shown.
    pub fn format(&self) -> &ValueFormat {
        &self.format
    }

    /// A continuous parameter.
    pub fn continuous(
        id: &str,
        name: &str,
        range: ValueRange,
        default_plain: f32,
        format: ValueFormat,
    ) -> Result<Self, MetaError> {
        if id.is_empty() {
            return Err(MetaError::EmptyId);
        }
        if name.is_empty() {
            return Err(MetaError::EmptyName);
        }
        if !(default_plain.is_finite()
            && range.min() <= default_plain
            && default_plain <= range.max())
        {
            return Err(MetaError::DefaultOutsideRange(default_plain));
        }
        Ok(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: ParamKind::Continuous,
            range,
            default_plain,
            format,
        })
    }

    /// A parameter that takes one of `steps`; the range spans the first to the last step.
    pub fn stepped(
        id: &str,
        name: &str,
        steps: Steps,
        default_plain: f32,
        format: ValueFormat,
    ) -> Result<Self, MetaError> {
        let values = steps.values();
        let range = ValueRange::linear(values[0], values[values.len() - 1])?;
        let mut built = Self::continuous(id, name, range, default_plain, format)?;
        if values.first() != Some(&built.range.min()) || values.last() != Some(&built.range.max()) {
            return Err(MetaError::StepsOutsideRange);
        }
        built.kind = ParamKind::Stepped(steps);
        Ok(built)
    }

    /// An on/off parameter.
    pub fn toggle(id: &str, name: &str, default_on: bool) -> Result<Self, MetaError> {
        let mut built = Self::continuous(
            id,
            name,
            ValueRange::UNIT,
            if default_on { 1.0 } else { 0.0 },
            ValueFormat::Number {
                precision: 0,
                suffix: String::new(),
            },
        )?;
        built.kind = ParamKind::Toggle;
        Ok(built)
    }

    /// A choice between at least two named options.
    pub fn choice(
        id: &str,
        name: &str,
        options: Vec<String>,
        default_index: usize,
    ) -> Result<Self, MetaError> {
        if options.len() < 2 {
            return Err(MetaError::TooFewOptions);
        }
        if default_index >= options.len() {
            return Err(MetaError::DefaultIndex(default_index));
        }
        let range = ValueRange::linear(0.0, (options.len() - 1) as f32)?;
        let default_plain = default_index as f32;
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
        )
        .unwrap();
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
        assert_eq!(meta.range().min(), 1.0);
        assert_eq!(meta.range().max(), 10.0);
        assert!((meta.default_normalized().get() - 2.0 / 9.0).abs() < 1e-6);
    }

    #[test]
    fn a_toggle_is_normalised_zero_or_one() {
        assert_eq!(
            ParamMeta::toggle("bypass", "Bypass", true)
                .unwrap()
                .default_normalized()
                .get(),
            1.0
        );
        assert_eq!(
            ParamMeta::toggle("bypass", "Bypass", false)
                .unwrap()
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

    #[test]
    fn an_empty_id_or_name_is_rejected() {
        let range = ValueRange::linear(0.0, 1.0).unwrap();
        assert_eq!(
            ParamMeta::continuous(
                "",
                "X",
                range,
                0.5,
                ValueFormat::Number {
                    precision: 0,
                    suffix: String::new(),
                }
            ),
            Err(MetaError::EmptyId)
        );
        assert_eq!(
            ParamMeta::continuous(
                "x",
                "",
                range,
                0.5,
                ValueFormat::Number {
                    precision: 0,
                    suffix: String::new(),
                }
            ),
            Err(MetaError::EmptyName)
        );
    }

    #[test]
    fn a_default_outside_the_range_is_rejected() {
        let range = ValueRange::linear(0.0, 10.0).unwrap();
        assert_eq!(
            ParamMeta::continuous(
                "x",
                "X",
                range,
                11.0,
                ValueFormat::Number {
                    precision: 0,
                    suffix: String::new(),
                }
            ),
            Err(MetaError::DefaultOutsideRange(11.0))
        );
        assert!(
            ParamMeta::continuous(
                "x",
                "X",
                range,
                f32::NAN,
                ValueFormat::Number {
                    precision: 0,
                    suffix: String::new(),
                }
            )
            .is_err()
        );
    }

    #[test]
    fn steps_must_span_the_range() {
        let steps = Steps::new([2.0, 3.0, 4.0]).unwrap();
        let meta = ParamMeta::stepped(
            "x",
            "X",
            steps,
            3.0,
            ValueFormat::Number {
                precision: 0,
                suffix: String::new(),
            },
        )
        .unwrap();
        assert_eq!(meta.range().min(), 2.0);
        assert_eq!(meta.range().max(), 4.0);
    }

    #[test]
    fn a_choice_needs_two_options() {
        assert_eq!(
            ParamMeta::choice("x", "X", vec!["Only".to_owned()], 0),
            Err(MetaError::TooFewOptions)
        );
    }

    #[test]
    fn a_choice_default_index_must_exist() {
        let options = vec!["A".to_owned(), "B".to_owned()];
        assert_eq!(
            ParamMeta::choice("x", "X", options, 2),
            Err(MetaError::DefaultIndex(2))
        );
    }

    #[test]
    fn the_accessors_return_what_was_given() {
        let range = ValueRange::linear(0.0, 10.0).unwrap();
        let meta = ParamMeta::continuous(
            "x",
            "X",
            range,
            5.0,
            ValueFormat::Number {
                precision: 1,
                suffix: String::new(),
            },
        )
        .unwrap();
        assert_eq!(meta.id(), "x");
        assert_eq!(meta.name(), "X");
        assert_eq!(meta.range().min(), 0.0);
        assert_eq!(meta.default_plain(), 5.0);
    }
}
