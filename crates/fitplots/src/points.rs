//! The points of an evaluation: every measurement with its simulated value, its sigma and its
//! residual, grouped into the panels and coloured by the other dimension.

use crate::build::category_color;
use crate::input::{Evaluation, Group};

/// A measurement with what the model gives for it.
#[derive(Debug, Clone)]
pub struct Point {
    /// The index of its panel (or row) in [`Points::groups`].
    pub group: usize,
    /// The index of its colour in [`Points::colors`].
    pub color: usize,
    /// The time.
    pub time: f64,
    /// The measured value.
    pub measured: f64,
    /// The simulated value.
    pub simulated: f64,
    /// The standard deviation of its noise, NaN without one.
    pub sigma: f64,
}

impl Point {
    /// The residual `(y - f(x)) / sigma` of PEtab, `y - f(x)` without a sigma.
    pub fn residual(&self, weighted: bool) -> f64 {
        let r = self.measured - self.simulated;
        if weighted { r / self.sigma } else { r }
    }
}

/// The points of an evaluation in the order of the measurements.
#[derive(Debug, Clone)]
pub struct Points {
    /// The names of the panels, in the order of their first measurement.
    pub groups: Vec<String>,
    /// The names of the colours (the other dimension), in the order of their first measurement.
    pub colors: Vec<String>,
    /// The points.
    pub points: Vec<Point>,
    /// Whether the residuals are weighted by a sigma of every measurement.
    pub weighted: bool,
    /// What the panels are of.
    pub by: Group,
}

/// The name of a missing experiment.
pub(crate) const NO_EXPERIMENT: &str = "(no experiment)";

/// The index of a name in names, appended when new.
fn index_of(names: &mut Vec<String>, name: &str) -> usize {
    match names.iter().position(|n| n == name) {
        Some(k) => k,
        None => {
            names.push(name.to_owned());
            names.len() - 1
        }
    }
}

impl Points {
    /// The points of an evaluation.
    ///
    /// # Errors
    ///
    /// Arrays whose lengths differ from the measurements.
    pub fn of(e: &Evaluation) -> Result<Points, String> {
        let n = e.measurements.len();
        if e.simulated.len() != n {
            return Err(format!(
                "{n} measurements and {} simulated values",
                e.simulated.len()
            ));
        }
        if let Some(sigma) = &e.sigma
            && sigma.len() != n
        {
            return Err(format!("{n} measurements and {} sigmas", sigma.len()));
        }
        let mut groups = Vec::new();
        let mut colors = Vec::new();
        let mut points = Vec::with_capacity(n);
        for (k, m) in e.measurements.iter().enumerate() {
            let experiment = m
                .experiment
                .as_deref()
                .filter(|x| !x.is_empty())
                .unwrap_or(NO_EXPERIMENT);
            let (group, color) = match e.by {
                Group::Observable => (m.observable.as_str(), experiment),
                Group::Experiment => (experiment, m.observable.as_str()),
            };
            points.push(Point {
                group: index_of(&mut groups, group),
                color: index_of(&mut colors, color),
                time: m.time,
                measured: m.measurement,
                simulated: e.simulated[k],
                sigma: e.sigma.as_ref().map_or(f64::NAN, |s| s[k]),
            });
        }
        let weighted = e.sigma.is_some();
        Ok(Points {
            groups,
            colors,
            points,
            weighted,
            by: e.by,
        })
    }

    /// The points of a panel.
    pub fn of_group(&self, group: usize) -> impl Iterator<Item = &Point> {
        self.points.iter().filter(move |p| p.group == group)
    }

    /// The colour of the colour `k`.
    pub fn color(&self, k: usize) -> String {
        category_color(k, self.colors.len())
    }

    /// The legend group of the colour `k`: its name.
    pub fn color_group(&self, k: usize) -> String {
        self.colors[k].clone()
    }

    /// Whether the colours are no names: the measurements of a problem without experiments,
    /// whose single colour has no legend entry.
    pub fn unnamed(&self) -> bool {
        self.colors.len() == 1 && self.colors[0] == NO_EXPERIMENT
    }

    /// The title of the legend of the colours.
    pub fn color_title(&self) -> &'static str {
        match self.by {
            Group::Observable => "experiment",
            Group::Experiment => "observable",
        }
    }
}
