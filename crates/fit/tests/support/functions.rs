//! The plain functions of the tests of the models of the trust region (`tests/bfgs.rs`,
//! `tests/subspace.rs`): a decay against data and the function of Rosenbrock.

use sbmlsim_fit::{FitError, Objective};

/// The residuals of a decay `a exp(-k t) + c` against data, or of the function of Rosenbrock.
pub struct Function {
    decay: bool,
    times: Vec<f64>,
    data: Vec<f64>,
}

impl Function {
    pub fn decay() -> Function {
        let times: Vec<f64> = (0..20).map(|k| 0.25 * f64::from(k)).collect();
        // data of a = 2.5, k = 1.3, c = 0.4 with a deterministic disturbance
        let data = times
            .iter()
            .enumerate()
            .map(|(i, t)| {
                2.5 * (-1.3 * t).exp() + 0.4 + 0.01 * (f64::from(u8::try_from(i).unwrap())).sin()
            })
            .collect();
        Function {
            decay: true,
            times,
            data,
        }
    }

    pub fn rosenbrock() -> Function {
        Function {
            decay: false,
            times: Vec::new(),
            data: Vec::new(),
        }
    }

    fn at(&self, x: &[f64]) -> Vec<f64> {
        if self.decay {
            self.times
                .iter()
                .zip(&self.data)
                .map(|(t, y)| x[0] * (-x[1] * t).exp() + x[2] - y)
                .collect()
        } else {
            vec![10.0 * (x[1] - x[0] * x[0]), 1.0 - x[0]]
        }
    }
}

impl Objective for Function {
    type Error = FitError;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        Ok(points.iter().map(|x| self.at(x)).collect())
    }

    fn sensitive(&self) -> bool {
        true
    }

    fn jacobian(&mut self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        Ok(if self.decay {
            self.times
                .iter()
                .flat_map(|t| {
                    let e = (-x[1] * t).exp();
                    [e, -x[0] * t * e, 1.0]
                })
                .collect()
        } else {
            vec![-20.0 * x[0], 10.0, -1.0, 0.0]
        })
    }
}

/// A problem of a test: the function, its start and its bounds.
pub type Case = (fn() -> Function, Vec<f64>, Vec<f64>, Vec<f64>);

/// The problems of the tests: the decay and the function of Rosenbrock, bounded and not.
pub fn cases() -> [Case; 4] {
    [
        (
            Function::decay,
            vec![1.0, 1.0, 0.0],
            vec![0.0, 0.0, -1.0],
            vec![10.0, 5.0, 1.0],
        ),
        (
            Function::decay,
            vec![1.0, 1.0, 0.0],
            vec![f64::NEG_INFINITY; 3],
            vec![f64::INFINITY; 3],
        ),
        (
            Function::rosenbrock,
            vec![-1.2, 1.0],
            vec![f64::NEG_INFINITY; 2],
            vec![f64::INFINITY; 2],
        ),
        (
            Function::rosenbrock,
            vec![-1.2, 1.0],
            vec![-2.0, -2.0],
            vec![2.0, 2.0],
        ),
    ]
}
