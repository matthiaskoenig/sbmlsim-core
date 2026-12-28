//! The analyses of a document give the same bits on every target: a hash of the answers of the
//! Fisher information, the posterior, the metrics, the profiles and a predictive check of the
//! documents `toy_decay` and `posterior_correlated` over a source of plain arithmetic and libm
//! (the residuals of the decay of the toy and of a line through the data of the posterior),
//! natively and in wasm (`cargo test -p sbmlsim-fitproblem --target wasm32-wasip1`). The
//! fixtures are compiled into the test, so it reads no file.

mod support;

use sbmlsim_fitproblem::analyses::{
    Analyses, AnalysisRequest, FisherOptions, Miss, Of, ParameterSet, PosteriorOptions,
    PredictiveOptions, PredictiveRequest, ProfileRequest, ProfileSettings, Rows, Source,
    Variability, run_analyses,
};
use sbmlsim_fitproblem::{FitProblem, build};
use sbmlsim_scan::Ordered;
use support::Case;

/// A source of plain arithmetic over the data of a document: the decay `exp(-k t)` of the toy
/// (`k` searched on `log10`) or the line `p1 + p2 t` of the posterior (on the linear scale),
/// with the rows of two priors of the posterior.
struct Plain {
    times: Vec<f64>,
    data: Vec<f64>,
    toy: bool,
}

impl Plain {
    fn new(document: &FitProblem) -> Plain {
        let mapping = &document.mappings[0];
        Plain {
            times: mapping.data.x.clone().unwrap(),
            data: mapping.data.y.clone(),
            toy: document.id == "toy_decay",
        }
    }

    fn predictions(&self, of: Of, point: &[f64]) -> Vec<f64> {
        if self.toy {
            let k = if of == Of::Subjects {
                point[0]
            } else {
                libm::pow(10.0, point[0])
            };
            let volume = point.get(1).copied().unwrap_or(1.0);
            self.times
                .iter()
                .map(|t| libm::exp(-k * t) * libm::sqrt(volume))
                .collect()
        } else {
            self.times.iter().map(|t| point[0] + point[1] * t).collect()
        }
    }
}

impl Source for Plain {
    fn residuals(&mut self, of: Of, points: &[Vec<f64>]) -> Result<Vec<Rows>, Miss> {
        Ok(points
            .iter()
            .map(|point| {
                let predictions = self.predictions(of, point);
                if matches!(of, Of::Predictions | Of::Simulated | Of::Subjects) {
                    return predictions;
                }
                let noise = if self.toy { 1.0 } else { 0.1 };
                let mut rows: Vec<f64> = predictions
                    .iter()
                    .zip(&self.data)
                    .map(|(p, y)| (p - y) / noise)
                    .collect();
                if !self.toy {
                    rows.push((point[0] - 1.3) / 0.2);
                    rows.push(libm::sqrt(1.0 + libm::pow(point[1] - 1.9, 2.0) / 0.09));
                }
                rows
            })
            .map(|values| Rows {
                values,
                failed: false,
            })
            .collect())
    }

    fn sensitivities(&mut self, point: &[f64]) -> Result<Vec<f64>, Miss> {
        if self.toy {
            let k = libm::pow(10.0, point[0]);
            let dk = k * std::f64::consts::LN_10;
            Ok(self
                .times
                .iter()
                .map(|t| -t * libm::exp(-k * t) * dk)
                .collect())
        } else {
            let mut rows = Vec::new();
            for t in &self.times {
                rows.extend([1.0 / 0.1, t / 0.1]);
            }
            let d = point[1] - 1.9;
            rows.extend([1.0 / 0.2, 0.0]);
            rows.extend([0.0, d / 0.09 / libm::sqrt(1.0 + d * d / 0.09)]);
            Ok(rows)
        }
    }
}

/// The FNV-1a hash of a text.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The records of the two documents and the SBML of their models, by their files.
const RECORDS: &[(&str, &str)] = &[
    (
        "toy_decay",
        include_str!("../../../testdata/fit/toy_decay.json"),
    ),
    (
        "posterior_correlated",
        include_str!("../../../testdata/fit/posterior_correlated.json"),
    ),
];
const MODELS: &[(&str, &str)] = &[
    (
        "toy-127df29798f6.xml",
        include_str!("../../../testdata/fit/models/toy-127df29798f6.xml"),
    ),
    (
        "observables-8c0978b165fa.xml",
        include_str!("../../../testdata/fit/models/observables-8c0978b165fa.xml"),
    ),
];

/// The JSON of the answers of every analysis of the two documents.
fn answers() -> String {
    let mut texts = Vec::new();
    for ((name, text), values) in RECORDS
        .iter()
        .zip([vec![("k", 0.2)], vec![("p1", 1.2), ("p2", 2.0)]])
    {
        let case = Case::of_text(name, text);
        let document = case.document();
        let models = case.models_of(MODELS);
        let built = build(&document, &models).unwrap();
        let mut analyses = Analyses::new(&document, &built).unwrap();
        let variability: Variability = serde_json::from_str(
            r#"{"factors": {"k": {"type": "LogNormal", "median": null, "cv": 0.3},
                "Vc": {"type": "LogNormal", "median": null, "cv": 0.2}},
                "covariance": [{"targets": ["k", "Vc"], "matrix": [[1.0, 0.4], [0.4, 1.0]],
                "kind": "correlation", "scale": "linear", "units": null}]}"#,
        )
        .unwrap();
        let toy = *name == "toy_decay";
        if toy {
            analyses = analyses
                .with_variability(&models, &variability, None)
                .unwrap();
        }
        let request = AnalysisRequest {
            sample: None,
            parameter_set: Some(ParameterSet {
                sid: "plain".to_string(),
                values: Ordered(values.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()),
            }),
            fisher: Some(FisherOptions::default()),
            posterior: Some(PosteriorOptions::default()),
            metrics: true,
            profile: Some(ProfileRequest {
                settings: ProfileSettings {
                    max_points: 4,
                    ..ProfileSettings::default()
                },
                pids: Vec::new(),
            }),
            predictive_check: toy.then(|| PredictiveRequest {
                parameters: vec![vec![0.2], vec![0.25]],
                variability: variability.clone(),
                options: PredictiveOptions {
                    groups: 10,
                    ..PredictiveOptions::new(8, 5)
                },
            }),
        };
        let mut source = Plain::new(&document);
        let answer = run_analyses(&analyses, &mut source, &request, None)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        texts.push(serde_json::to_string(&answer).unwrap());
    }
    texts.join("\n")
}

#[test]
fn the_analyses_give_the_same_bits_on_every_target() {
    let text = answers();
    assert_eq!(fnv(&text), 0x0ba3_49ea_b60a_b42e, "{text}");
}
