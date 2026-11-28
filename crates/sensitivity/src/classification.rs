//! The classification of sensitivities and uncertainties of the IPCS guidance for
//! physiologically based pharmacokinetic models: `sbmlsim.sensitivity.classification` of sbmlsim
//! 0.56.
//!
//! A value is classified by its absolute value against the lower bounds of the classes, the
//! highest class first; an undefined value (`NaN`) has no class, so one undefined index does not
//! stop the classification of the others, and an infinite one is in the highest class.
//!
//! - Sensitivity, of a normalized local sensitivity `S`: high `|S| >= 0.5`, medium
//!   `0.2 <= |S| < 0.5`, low `0.1 <= |S| < 0.2`, negligible `|S| < 0.1`.
//! - Uncertainty, of `U = (P97.5 - P2.5) / P50`, negative for an output with a negative median:
//!   high `|U| >= 2`, medium `0.3 <= |U| < 2`, low `|U| < 0.3`.
//!
//! Reference: International Programme on Chemical Safety (IPCS). Characterization and
//! application of physiologically based pharmacokinetic models in risk assessment. World Health
//! Organization; 2010.

/// The classifications of the IPCS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Classification {
    /// The classes of a normalized local sensitivity.
    Sensitivity,
    /// The classes of an uncertainty `(P97.5 - P2.5) / P50`.
    Uncertainty,
}

impl Classification {
    /// The classification of its name, `sensitivity` or `uncertainty`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "sensitivity" => Some(Self::Sensitivity),
            "uncertainty" => Some(Self::Uncertainty),
            _ => None,
        }
    }

    /// The classification of its name, the error of the bindings of another one.
    ///
    /// # Errors
    ///
    /// For a name which is neither `sensitivity` nor `uncertainty`.
    pub fn parse(name: &str) -> crate::Result<Self> {
        Self::from_name(name).ok_or_else(|| {
            crate::SensitivityError::new(format!(
                "The classification is 'sensitivity' or 'uncertainty', not '{name}'."
            ))
        })
    }

    /// The name of the classification.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sensitivity => "sensitivity",
            Self::Uncertainty => "uncertainty",
        }
    }

    /// The classes, the highest first, each with the lower bound of its absolute values.
    pub fn classes(self) -> &'static [(&'static str, f64)] {
        match self {
            Self::Sensitivity => &[
                ("high", 0.5),
                ("medium", 0.2),
                ("low", 0.1),
                ("negligible", 0.0),
            ],
            Self::Uncertainty => &[("high", 2.0), ("medium", 0.3), ("low", 0.0)],
        }
    }

    /// The position of the class of a value in [`Classification::classes`], `None` of `NaN`.
    fn position(self, value: f64) -> Option<usize> {
        let magnitude = value.abs();
        if magnitude.is_nan() {
            return None;
        }
        let classes = self.classes();
        Some(
            classes
                .iter()
                .position(|&(_, bound)| magnitude >= bound)
                .unwrap_or(classes.len() - 1),
        )
    }

    /// The class of a value, `None` of `NaN`.
    pub fn class(self, value: f64) -> Option<&'static str> {
        self.position(value).map(|at| self.classes()[at].0)
    }

    /// The symbol of the class of a value: for a sensitivity its sign once per class above
    /// negligible (`+++` of a high positive, `-` of a low negative sensitivity, empty of a
    /// negligible or undefined one), for an uncertainty a star per class in angle brackets
    /// (`<***>` of a high, `<*>` of a low uncertainty, empty of an undefined one).
    pub fn symbol(self, value: f64) -> String {
        let Some(at) = self.position(value) else {
            return String::new();
        };
        let stars = self.classes().len() - 1 - at;
        match self {
            Self::Sensitivity => {
                let sign = if value >= 0.0 { "+" } else { "-" };
                sign.repeat(stars)
            }
            Self::Uncertainty => format!("<{}>", "*".repeat(stars + 1)),
        }
    }
}

/// The class of every value, `None` of `NaN`.
pub fn classify(values: &[f64], classification: Classification) -> Vec<Option<&'static str>> {
    values
        .iter()
        .map(|&value| classification.class(value))
        .collect()
}

/// The symbol of the class of every value, see [`Classification::symbol`].
pub fn symbols(values: &[f64], classification: Classification) -> Vec<String> {
    values
        .iter()
        .map(|&value| classification.symbol(value))
        .collect()
}
