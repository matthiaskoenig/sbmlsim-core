//! The optimizers of a fit give the same bits on every target: a hash of the bits of the optima,
//! the residuals, the counts and the statuses of the trust region (every robust loss, the
//! scales of `x_scale`, a relative `diff_step`, without bounds) and of the differential
//! evolution with its polish (two runs of one seed) over a function of plain arithmetic and
//! libm, natively and in wasm (`cargo test -p sbmlsim-fitproblem --target wasm32-wasip1`).

use sbmlsim_fit::{
    Algorithm, Evolution, FitError, Loss, Minimum, Objective, Settings, XScale, minimize,
};

/// The residuals of a decay `a exp(-b t) + c` against data with two outliers.
struct Decay {
    times: Vec<f64>,
    data: Vec<f64>,
}

impl Decay {
    fn new() -> Decay {
        let times: Vec<f64> = (0..21).map(|i| f64::from(i) * 0.5).collect();
        let mut data: Vec<f64> = times
            .iter()
            .map(|t| 2.5 * libm::exp(-0.4 * t) + 0.3 + 0.02 * libm::sin(7.0 * t))
            .collect();
        data[4] += 1.5;
        data[13] -= 1.0;
        Decay { times, data }
    }
}

impl Objective for Decay {
    type Error = FitError;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        Ok(points
            .iter()
            .map(|x| {
                self.times
                    .iter()
                    .zip(&self.data)
                    .map(|(t, y)| x[0] * libm::exp(-x[1] * t) + x[2] - y)
                    .collect()
            })
            .collect())
    }

    fn sensitive(&self) -> bool {
        false
    }

    fn jacobian(&mut self, _: &[f64]) -> Result<Vec<f64>, FitError> {
        unreachable!("the decay has no jacobian of its own")
    }
}

/// FNV-1a of the bits of the numbers.
fn hash(values: &[f64]) -> u64 {
    values.iter().fold(0xcbf2_9ce4_8422_2325, |state, value| {
        value
            .to_bits()
            .to_le_bytes()
            .iter()
            .fold(state, |s, &byte| {
                (s ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            })
    })
}

/// The numbers of a minimum, its status as the bytes of its text.
fn numbers(minimum: &Minimum, out: &mut Vec<f64>) {
    out.extend(&minimum.x);
    out.extend(&minimum.residuals);
    out.push(minimum.cost);
    out.extend([
        minimum.iterations as f64,
        minimum.evaluations as f64,
        minimum.jacobians as f64,
    ]);
    out.extend(minimum.status.bytes().map(f64::from));
    out.extend(
        minimum
            .polish_status
            .iter()
            .flat_map(|s| s.bytes())
            .map(f64::from),
    );
}

fn least_squares() -> Settings {
    Settings {
        gradient_tolerance: Some(1e-10),
        step_tolerance: Some(1e-10),
        cost_tolerance: Some(1e-10),
        max_iterations: 300,
        ..Settings::default()
    }
}

#[test]
fn the_optimizers_have_the_same_bits_on_every_target() {
    let start = [1.0, 1.0, 0.0];
    let (lower, upper) = ([0.0, 0.0, -1.0], [10.0, 5.0, 1.0]);
    let mut values = Vec::new();
    let mut runs: Vec<(Settings, bool)> = Vec::new();
    for loss in [
        Loss::Linear,
        Loss::SoftL1,
        Loss::Huber,
        Loss::Cauchy,
        Loss::Arctan,
    ] {
        runs.push((
            Settings {
                loss,
                f_scale: 0.1,
                ..least_squares()
            },
            true,
        ));
    }
    runs.push((
        Settings {
            x_scale: XScale::Jacobian,
            diff_step: Some(1e-3),
            ..least_squares()
        },
        true,
    ));
    runs.push((
        Settings {
            x_scale: XScale::Each(vec![0.5, 1.0, 2.0]),
            ..least_squares()
        },
        true,
    ));
    runs.push((least_squares(), false));
    let evolution = Settings {
        algorithm: Algorithm::DifferentialEvolution(Evolution {
            seed: 7,
            population: Some(12),
            ..Evolution::default()
        }),
        max_iterations: 20,
        ..least_squares()
    };
    for (settings, bounded) in &runs {
        let (lower, upper) = if *bounded {
            (lower.to_vec(), upper.to_vec())
        } else {
            (vec![f64::NEG_INFINITY; 3], vec![f64::INFINITY; 3])
        };
        let minimum = minimize(&mut Decay::new(), settings, &start, &lower, &upper, 0).unwrap();
        numbers(&minimum, &mut values);
    }
    for run in 0..2 {
        let minimum = minimize(&mut Decay::new(), &evolution, &start, &lower, &upper, run).unwrap();
        assert!(minimum.polish_status.is_some(), "{}", minimum.status);
        numbers(&minimum, &mut values);
    }
    let hash = hash(&values);
    println!("hash: {hash:#018x}");
    assert_eq!(hash, 0xb431_2335_e4cf_e9dc);
}
