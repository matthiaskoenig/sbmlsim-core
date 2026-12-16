//! The points of an evaluation: every measurement with its simulated value, its sigma and its
//! residual, grouped into the panels and coloured by the other dimension.

use crate::build::category_color;
use crate::input::{Evaluation, Group, Noise};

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
    /// The standard deviation of its noise, NaN without one; of the logarithm of the value for
    /// a logarithmic noise.
    pub sigma: f64,
    /// The distribution of its noise.
    pub noise: Noise,
}

impl Noise {
    /// Central 95% half-width in units of the PEtab noise scale.
    pub(crate) fn critical(&self) -> f64 {
        match self {
            Noise::Normal | Noise::LogNormal => 1.959_963_984_540_054,
            Noise::Laplace | Noise::LogLaplace => libm::log(20.0),
        }
    }

    /// Standard deviation in units of the PEtab noise scale.
    pub(crate) fn sd_factor(&self) -> f64 {
        match self {
            Noise::Normal | Noise::LogNormal => 1.0,
            Noise::Laplace | Noise::LogLaplace => std::f64::consts::SQRT_2,
        }
    }

    /// Bounds for a new observation, conditional on the fitted parameters.
    pub(crate) fn interval(&self, f: f64, sigma: f64) -> Option<(f64, f64)> {
        let h = self.critical() * sigma;
        if !f.is_finite() || !(h.is_finite() && h > 0.0) {
            return None;
        }
        let (lo, hi) = if self.logarithmic() {
            if f <= 0.0 {
                return None;
            }
            (f * libm::exp(-h), f * libm::exp(h))
        } else {
            (f - h, f + h)
        };
        (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
    }
}

impl Point {
    pub fn interval(&self) -> Option<(f64, f64)> {
        self.noise.interval(self.simulated, self.sigma)
    }

    /// The residual `(y - f(x)) / sigma` of PEtab, `y - f(x)` without a sigma; of the natural
    /// logarithms of both for a logarithmic noise, NaN where one of them is not positive.
    pub fn residual(&self, weighted: bool) -> f64 {
        let r = if self.noise.logarithmic() {
            if self.measured > 0.0 && self.simulated > 0.0 {
                libm::log(self.measured) - libm::log(self.simulated)
            } else {
                f64::NAN
            }
        } else {
            self.measured - self.simulated
        };
        if weighted { r / self.sigma } else { r }
    }

    /// The error bars of the measurement, below and above it: its sigma, or for a logarithmic
    /// noise the ones of the sigma of its logarithm, from `y e^-sigma` to `y e^sigma`.
    pub fn errors(&self) -> (f64, f64) {
        if self.noise.logarithmic() {
            (
                self.measured * (1.0 - libm::exp(-self.sigma)),
                self.measured * (libm::exp(self.sigma) - 1.0),
            )
        } else {
            (self.sigma, self.sigma)
        }
    }
}

/// What the residuals of the points are of: the values, their logarithms, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Residuals {
    /// Every noise is of the values.
    Linear,
    /// Every noise is of the logarithms.
    Logarithmic,
    /// Some of either.
    Mixed,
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
        let mut of_observable = Vec::new();
        for o in e.observables.iter().flatten() {
            let noise = Noise::from_name(o.noise_distribution.as_deref().unwrap_or(""))?;
            of_observable.push((o.observable.as_str(), noise));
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
            let noise = match m.noise_distribution.as_deref().map(str::trim) {
                Some(name) if !name.is_empty() => Noise::from_name(name)?,
                _ => of_observable
                    .iter()
                    .find(|(id, _)| *id == m.observable)
                    .map_or(Noise::Normal, |(_, noise)| *noise),
            };
            points.push(Point {
                group: index_of(&mut groups, group),
                color: index_of(&mut colors, color),
                time: m.time,
                measured: m.measurement,
                simulated: e.simulated[k],
                sigma: e
                    .sigma
                    .as_ref()
                    .map(|s| s[k])
                    .filter(|s| s.is_finite() && *s > 0.0)
                    .unwrap_or(f64::NAN),
                noise,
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

    /// What the residuals of the points are of.
    pub fn residuals(&self) -> Residuals {
        let logarithmic = self.points.iter().filter(|p| p.noise.logarithmic()).count();
        if logarithmic == 0 {
            Residuals::Linear
        } else if logarithmic == self.points.len() {
            Residuals::Logarithmic
        } else {
            Residuals::Mixed
        }
    }

    /// The label of an axis of the residuals, of their squares for `squared`: the formula of
    /// PEtab, of the logarithms for a logarithmic noise.
    pub fn residual_label(&self, squared: bool) -> &'static str {
        match (self.residuals(), self.weighted, squared) {
            (Residuals::Linear, true, false) => "Standardized residual (y - f(x)) / SD",
            (Residuals::Linear, false, false) => "Residual y - f(x)",
            (Residuals::Logarithmic, true, false) => "Standardized residual (ln y - ln f(x)) / SD",
            (Residuals::Logarithmic, false, false) => "Residual ln y - ln f(x)",
            (Residuals::Mixed, true, false) => "Standardized residual (log for log noise)",
            (Residuals::Mixed, false, false) => "Residual, of ln y for a log noise",
            (Residuals::Linear, true, true) => "Cost Σ ((y - f(x)) / σ)²",
            (Residuals::Linear, false, true) => "Cost Σ (y - f(x))²",
            (Residuals::Logarithmic, true, true) => "Cost Σ ((ln y - ln f(x)) / σ)²",
            (Residuals::Logarithmic, false, true) => "Cost Σ (ln y - ln f(x))²",
            (Residuals::Mixed, true, true) => "Cost Σ r² of the weighted residuals r",
            (Residuals::Mixed, false, true) => "Cost Σ r² of the residuals r",
        }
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

pub const INTERVAL: &str = "noise:interval";

/// Disjoint segments at evaluated rows only. Joining rows would interpolate an
/// arbitrary noise formula, potentially even between different experiments.
#[derive(Default)]
pub struct Intervals {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
}

impl Intervals {
    pub fn push(&mut self, a: (f64, f64), b: (f64, f64)) {
        if !self.x.is_empty() {
            self.x.push(f64::NAN);
            self.y.push(f64::NAN);
        }
        self.x.extend([a.0, b.0]);
        self.y.extend([a.1, b.1]);
    }

    pub fn draw(self, plot: &mut sbmlsim_plot::Plot, k: usize) {
        use crate::build::{curve, labelled, line_style};
        if !self.x.is_empty() {
            let mut style = line_style("#008880", sbmlsim_plot::LineType::Solid, 4.0);
            style.opacity = 0.32;
            plot.elements.insert(
                0,
                labelled(
                    curve(format!("interval_{k}"), self.x, self.y, style),
                    "95% prediction interval",
                    INTERVAL,
                ),
            );
        }
    }
}
