//! The test data which the tests of the C target (`c_target.rs`, `qfunction.rs`, `cuda.rs`), of
//! the stepper of the engine (`crates/engine/tests/stepper.rs`, `driven.rs`) and of the batched
//! kernel (`crates/codegen/tests/kernel.rs`) share, the latter three including this file by its
//! path: the cell model of `testdata/models` with its 50 seeded parameter sets, the small models
//! of the integrator (`linear`, `blow_up`, `with_event`), the model of a driven species of a
//! closed form (`uptake`), and the cases of the SBML Test Suite with events and with an algebraic
//! rule; the steppers of the engine on a model (`steppers`, `cell_steppers`), the cell model as
//! points of the CUDA target (`CELL_POINT_PARAMETERS`, `cell_points`), the model of a failing
//! point (`cubic`), the host build of the CUDA target with its points (`cuda_host_library`,
//! `CudaPoints`, `cuda_step`), and NVRTC for the tests on a GPU (`nvcc`, `nvrtc_dirs`,
//! `nvrtc_driver`, `run`).
//!
//! The tests over `testdata/cases` need `uv run scripts/prepare_testsuite.py` and skip with a
//! note when the directory is absent, unless `SBMLSIM_CORE_REQUIRE_CASES` is set (the jobs of
//! the suite in CI), where they fail.

// every test crate which includes this file uses a part of it
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The cases with events: a delay (00071), priorities (00934), an event which assigns a
/// compartment of a species of a concentration (01506).
pub const EVENT_CASES: [&str; 3] = ["00071", "00934", "01506"];

/// The cases with an algebraic rule, which IDA integrates (00039).
pub const ALGEBRAIC_CASES: [&str; 1] = ["00039"];

/// The namespace declaration of MathML.
pub const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

/// The directory `testdata` of the workspace.
pub fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata")
}

/// The SBML of the cell model of `testdata/models`.
pub fn cell_model() -> String {
    fs::read_to_string(testdata().join("models/spt_liver_cell.xml")).unwrap()
}

/// SplitMix64, a seeded generator of uniform numbers in `[0, 1)`.
pub struct Random(pub u64);

impl Random {
    pub fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.uniform()
    }
}

/// The 50 parameter sets of the cell model, seeded: its pattern, the protein and the position
/// of the cell, and the concentration of the external substrate, as pre-initialization values.
pub fn cell_parameter_sets() -> Vec<Vec<(String, f64)>> {
    let mut random = Random(7);
    (0..50)
        .map(|_| {
            vec![
                ("pattern".to_string(), 7.0),
                ("protein_ext".to_string(), random.uniform()),
                ("position".to_string(), random.uniform()),
                ("[S_ext]".to_string(), random.between(0.0, 5.0)),
            ]
        })
        .collect()
}

/// The directory of the prepared cases, `None` (with a note) where it is absent.
pub fn cases() -> Option<PathBuf> {
    let dir = testdata().join("cases");
    if dir.join("00001/case.json").is_file() {
        return Some(dir);
    }
    assert!(
        std::env::var_os("SBMLSIM_CORE_REQUIRE_CASES").is_none(),
        "{} is absent and SBMLSIM_CORE_REQUIRE_CASES is set",
        dir.display()
    );
    eprintln!(
        "note: {} is absent, run `uv run scripts/prepare_testsuite.py`; skipped",
        dir.display()
    );
    None
}

/// A prepared case of the suite: its model and the settings of its run.
pub struct Case {
    pub sbml: String,
    pub start: f64,
    pub duration: f64,
    pub steps: u32,
    pub selections: Vec<String>,
    pub absolute_tolerance: f64,
    pub relative_tolerance: f64,
}

impl Case {
    /// Reads the case of the directory `dir`.
    pub fn read(dir: &Path) -> Case {
        let settings: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("case.json")).unwrap()).unwrap();
        let number = |key: &str| settings[key].as_f64().unwrap();
        Case {
            sbml: fs::read_to_string(dir.join("model.xml")).unwrap(),
            start: number("start"),
            duration: number("duration"),
            steps: settings["steps"].as_u64().unwrap() as u32,
            selections: settings["selections"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_string())
                .collect(),
            absolute_tolerance: number("absolute_tolerance"),
            relative_tolerance: number("relative_tolerance"),
        }
    }
}

/// `x' = -x` and `y' = k (cos t - y)` with `k = 1`, `x(0) = 1`, `y(0) = 2`: `x = exp(-t)` and
/// `y = (cos t + sin t) / 2 + 3/2 exp(-t)`, a rate which depends on the time. (Not the
/// Prothero-Robinson problem `y' = -k (y - g(t)) + g'(t)` of a large `k`, on which RODAS4, as
/// every Rosenbrock method of its kind, loses order.)
pub fn linear() -> String {
    let time = r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#;
    let rate_y = format!(
        "<apply><times/><ci>k</ci><apply><minus/><apply><cos/>{time}</apply><ci>y</ci></apply></apply>"
    );
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="linear"><listOfParameters><parameter id="k" value="1" constant="true"/><parameter id="x" value="1" constant="false"/><parameter id="y" value="2" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {MATH}><apply><minus/><ci>x</ci></apply></math></rateRule><rateRule variable="y"><math {MATH}>{rate_y}</math></rateRule></listOfRules></model></sbml>"#
    )
}

/// A model of `x` with an event which halves it at `x < 0.5`.
pub fn with_event() -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="event"><listOfParameters><parameter id="x" value="1" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {MATH}><apply><minus/><ci>x</ci></apply></math></rateRule></listOfRules><listOfEvents><event useValuesFromTriggerTime="true"><trigger initialValue="true" persistent="true"><math {MATH}><apply><lt/><ci>x</ci><cn>0.5</cn></apply></math></trigger><listOfEventAssignments><eventAssignment variable="x"><math {MATH}><apply><divide/><ci>x</ci><cn>2</cn></apply></math></eventAssignment></listOfEventAssignments></event></listOfEvents></model></sbml>"#
    )
}

/// `y' = a y^2` with `y(0) = 1`: `y = 1 / (1 - a t)`, which grows without bound at `t = 1 / a`.
pub fn blow_up() -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="blow_up"><listOfParameters><parameter id="a" value="1" constant="true"/><parameter id="y" value="1" constant="false"/></listOfParameters><listOfRules><rateRule variable="y"><math {MATH}><apply><times/><ci>a</ci><ci>y</ci><ci>y</ci></apply></math></rateRule></listOfRules></model></sbml>"#
    )
}

/// The rate constant `k` of [`uptake`].
pub const UPTAKE_K: f64 = 0.7;
/// The size `Vb` of the blood of [`uptake`].
pub const UPTAKE_VB: f64 = 0.15;

/// `X -> C` of the rate `(k * blood) * X`, the amount of `X` times `k`: `X` in `blood`, whose
/// size is the parameter `Vb` (an initial assignment), given by the initial amount `0.3` (so
/// the initial value of its path, with `X` driven, is an initial evaluation, `0.3 / blood`), `C`
/// in `cell` of size 1. The product `k * blood` reads parameters only, a constant of the
/// optimizer. With `X` driven along `value + slope (t - t_ref)` the exchange over an interval is
/// `-k Vb` times the integral of the path.
pub fn uptake() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="uptake">
<listOfCompartments><compartment id="blood" constant="true"/><compartment id="cell" size="1" constant="true"/></listOfCompartments>
<listOfSpecies><species id="X" compartment="blood" initialAmount="0.3" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/><species id="C" compartment="cell" initialConcentration="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
<listOfParameters><parameter id="k" value="{UPTAKE_K}" constant="true"/><parameter id="Vb" value="{UPTAKE_VB}" constant="true"/></listOfParameters>
<listOfInitialAssignments><initialAssignment symbol="blood"><math {MATH}><ci>Vb</ci></math></initialAssignment></listOfInitialAssignments>
<listOfReactions><reaction id="R" reversible="false"><listOfReactants><speciesReference species="X" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="C" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {MATH}><apply><times/><apply><times/><ci>k</ci><ci>blood</ci></apply><ci>X</ci></apply></math></kineticLaw></reaction></listOfReactions>
</model></sbml>"#
    )
}

/// The integral of the path `value + slope (t - t_ref)` from `t0` to `t1`.
pub fn path_integral(value: f64, slope: f64, t_ref: f64, t0: f64, t1: f64) -> f64 {
    let primitive = |t: f64| value * t + slope * (t - t_ref).powi(2) / 2.0;
    primitive(t1) - primitive(t0)
}

/// The bound of the states of a driven model, the accumulators included: twice the one of the
/// QFunction on the undriven cell model, `DRIVEN_RELATIVE |y| + DRIVEN_ABSOLUTE`.
pub const DRIVEN_RELATIVE: f64 = 4e-6;
pub const DRIVEN_ABSOLUTE: f64 = 4e-9;

/// A driven model of the tests: its SBML, the species it drives, the changes of a point (its
/// pre-initialization values), a parameter behind a constant of the optimizer (which every
/// interval sets anew) and its range, the range of the paths, and the intervals.
pub struct Driven {
    pub sbml: String,
    pub ids: Vec<String>,
    pub changes: fn(&mut Random) -> Vec<(String, f64)>,
    pub hoisted: &'static str,
    pub hoisted_range: (f64, f64),
    pub path_range: f64,
    pub interval: f64,
    pub intervals: usize,
}

/// The driven models of the tests: [`uptake`] with `X` driven, of a closed form, and the cell
/// model with `S_ext` and `P_ext` driven.
pub fn driven_models() -> [Driven; 2] {
    let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect();
    [
        Driven {
            sbml: uptake(),
            ids: ids(&["X"]),
            changes: |_| vec![],
            hoisted: "k",
            hoisted_range: (0.1, 2.0),
            path_range: 5.0,
            interval: 1.0,
            intervals: 6,
        },
        Driven {
            sbml: cell_model(),
            ids: ids(&["S_ext", "P_ext"]),
            changes: |random| {
                vec![
                    ("pattern".to_string(), 7.0),
                    ("protein_ext".to_string(), random.uniform()),
                    ("position".to_string(), random.uniform()),
                ]
            },
            hoisted: "S2PT_Vmax",
            hoisted_range: (0.01, 0.1),
            path_range: 5.0,
            interval: 10.0,
            intervals: 6,
        },
    ]
}

impl Driven {
    /// The interval `k`: its start and its end.
    pub fn bounds(&self, k: usize) -> (f64, f64) {
        (self.interval * k as f64, self.interval * (k + 1) as f64)
    }

    /// The parameters a point sets at the start `t0` of an interval, as `(index, value)`: the
    /// reference time `t0`, a random path per species (positive over the interval) and a random
    /// value of the parameter `hoisted` (an index of `desc`).
    pub fn interval_values(
        &self,
        desc: &sbmlsim_abi::ModelDescription,
        hoisted: u32,
        random: &mut Random,
        t0: f64,
    ) -> Vec<(u32, f64)> {
        let mut values = vec![(desc.t_ref.unwrap(), t0)];
        for d in &desc.driven {
            let value = random.between(0.0, self.path_range);
            let slope = random.between(-value, self.path_range) / self.interval;
            values.extend([(d.value, value), (d.slope, slope)]);
        }
        let (low, high) = self.hoisted_range;
        values.push((hoisted, random.between(low, high)));
        values
    }
}

/// The species which the reactions of the species `id` change, `id` excepted: the amounts of
/// the cell the accumulator of `id` balances, when `id` is driven.
pub fn balanced_species(sbml: &str, id: &str) -> Vec<String> {
    let doc = sbmlsim_sbml::read(sbml).unwrap();
    let mut species: Vec<String> = Vec::new();
    for reaction in &doc.model.reactions {
        let changed = || reaction.reactants.iter().chain(&reaction.products);
        if changed().any(|r| r.species == id) {
            for r in changed() {
                if r.species != id && !species.contains(&r.species) {
                    species.push(r.species.clone());
                }
            }
        }
    }
    species
}

/// How a test of a driven model bounds the accumulators `X__exchange`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accumulators {
    /// Relative to themselves, as every other state: `DRIVEN_RELATIVE |y| + DRIVEN_ABSOLUTE`.
    Own,
    /// Relative to the amounts of the cell they balance, `DRIVEN_RELATIVE s + DRIVEN_ABSOLUTE`
    /// with `s` the sum of the absolute amounts of the species the reactions of the driven
    /// species change ([`balanced_species`]), the larger one of the start and the end of the
    /// interval. An accumulator is the difference of those amounts (their rates are linear
    /// invariants, which RODAS4 keeps), so the tolerances bound its error relative to them,
    /// not relative to the accumulator, which can be a hundredth of them.
    Balanced,
}

/// The largest difference of a test of a driven model relative to its bound, and the state of
/// it.
#[derive(Debug, Clone, PartialEq)]
pub struct Worst {
    /// The id of the state.
    pub state: String,
    /// Its difference over its bound, at most 1.
    pub ratio: f64,
}

impl std::fmt::Display for Worst {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at {:.3e} of its bound", self.state, self.ratio)
    }
}

/// 200 points of a driven model advanced by `advance` (the QFunction or the kernel, every point
/// from its control to `context.t1`) at the tolerances `rtol` and `atol`, against a stepper per
/// point of the native model of the C target ([`sbmlsim_c::generate_with`]) at 1e-12 and
/// 1e-14: each point with a random path per species and interval and a random value of the
/// parameter behind a constant ([`Driven::interval_values`]), the accumulators starting every
/// interval at 0. Every point is done after every interval and every state within its bound;
/// for [`uptake`], the exchange is also within the bound of its closed form. Gives the largest
/// difference relative to its bound and its state.
pub fn driven_against_steppers(
    model: &Driven,
    rtol: f64,
    atol: f64,
    accumulators: Accumulators,
    advance: &mut dyn FnMut(&mut sbmlsim_c::Points, &sbmlsim_c::RosenbrockContext),
) -> Worst {
    use sbmlsim_abi::{EntityKind, IntegratorSettings, Tolerance};
    use sbmlsim_c::{CModel, CONTROL, CONTROL_DONE, Library, Points, RosenbrockContext};
    use sbmlsim_engine::Stepper;
    use std::sync::Arc;

    let source = sbmlsim_c::generate_with(&model.sbml, &model.ids).unwrap();
    let desc = Arc::new(source.description);
    assert!(desc.n_constants > 0, "{}: no constant", desc.id);
    assert_eq!(desc.driven.len(), model.ids.len());
    let native = CModel::new(Library::build(&source.code).unwrap(), &desc).unwrap();
    let settings = IntegratorSettings {
        relative_tolerance: 1e-12,
        absolute_tolerance: Tolerance::Scalar(1e-14),
        ..IntegratorSettings::default()
    };
    let (n, m) = (desc.states.len(), desc.parameters.len());
    let state_of = |id: &str| desc.states.iter().position(|s| s.id == id).unwrap();
    let parameter_of = |id: &str| desc.parameters.iter().position(|p| p.id == id).unwrap();
    // the states of the amounts each accumulator balances
    let balanced: Vec<(usize, Vec<usize>)> = desc
        .driven
        .iter()
        .map(|d| {
            let states = balanced_species(&model.sbml, &d.id)
                .iter()
                .map(|id| {
                    let k = state_of(id);
                    assert!(
                        matches!(
                            desc.states[k].kind,
                            EntityKind::Species {
                                stores_concentration: false,
                                ..
                            }
                        ),
                        "{id} is an amount"
                    );
                    k
                })
                .collect::<Vec<_>>();
            assert!(!states.is_empty(), "{} balances no species", d.id);
            (d.exchange as usize, states)
        })
        .collect();
    let mut random = Random(23);
    let mut steppers: Vec<Stepper> = (0..200)
        .map(|_| {
            let changes = (model.changes)(&mut random);
            Stepper::new(
                Box::new(native.clone()),
                desc.clone(),
                settings.clone(),
                &changes,
                None,
            )
            .unwrap()
        })
        .collect();
    let mut points = Points {
        state: steppers.iter().flat_map(|s| s.state().to_vec()).collect(),
        parameters: steppers
            .iter()
            .flat_map(|s| s.parameters().to_vec())
            .collect(),
        control: vec![0.0; steppers.len() * CONTROL],
        counts: vec![0.0; steppers.len() * sbmlsim_c::COUNTS],
    };
    let hoisted = parameter_of(model.hoisted) as u32;
    let mut worst = Worst {
        state: String::new(),
        ratio: 0.0,
    };
    for k in 0..model.intervals {
        let (t0, t1) = model.bounds(k);
        let mut starts = Vec::with_capacity(steppers.len());
        for (i, stepper) in steppers.iter_mut().enumerate() {
            let values = model.interval_values(&desc, hoisted, &mut random, t0);
            stepper.set_parameters(&values).unwrap();
            points.parameters[i * m..(i + 1) * m].copy_from_slice(stepper.parameters());
            let mut y = stepper.state().to_vec();
            for d in &desc.driven {
                y[d.exchange as usize] = 0.0;
            }
            points.state[i * n..(i + 1) * n].copy_from_slice(&y);
            stepper.advance(&y, t0, t1).unwrap();
            starts.push(y);
        }
        points.start(t0);
        let context = RosenbrockContext {
            t1,
            rtol,
            atol,
            h_min: 1e-10,
            attempts: 1e6,
        };
        advance(&mut points, &context);
        for (i, stepper) in steppers.iter().enumerate() {
            let control = &points.control[i * CONTROL..(i + 1) * CONTROL];
            assert_eq!(control[CONTROL_DONE], 1.0, "{}, point {i}", desc.id);
            let state = &points.state[i * n..(i + 1) * n];
            let reference = stepper.state();
            for (s, (a, b)) in state.iter().zip(reference).enumerate() {
                let scale = match balanced.iter().find(|(e, _)| *e == s) {
                    Some((_, cell)) if accumulators == Accumulators::Balanced => {
                        let sum = |y: &[f64]| cell.iter().map(|&c| y[c].abs()).sum::<f64>();
                        sum(reference).max(sum(&starts[i]))
                    }
                    _ => b.abs(),
                };
                let bound = DRIVEN_RELATIVE * scale + DRIVEN_ABSOLUTE;
                let ratio = (a - b).abs() / bound;
                if ratio > worst.ratio {
                    worst = Worst {
                        state: desc.states[s].id.clone(),
                        ratio,
                    };
                }
                assert!(
                    (a - b).abs() <= bound,
                    "{}, point {i}, {} at {t1}: {a}, stepper {b}, bound {bound}",
                    desc.id,
                    desc.states[s].id
                );
            }
            if desc.id == "uptake" {
                let p = &points.parameters[i * m..(i + 1) * m];
                let d = &desc.driven[0];
                let exact = -p[parameter_of("k")]
                    * UPTAKE_VB
                    * path_integral(p[d.value as usize], p[d.slope as usize], t0, t0, t1);
                let exchange = state[d.exchange as usize];
                assert!(
                    (exchange - exact).abs() <= DRIVEN_RELATIVE * exact.abs() + DRIVEN_ABSOLUTE,
                    "point {i} at {t1}: exchange {exchange}, closed form {exact}"
                );
            }
        }
    }
    worst
}

/// A stepper of the cell model per parameter set, at tight tolerances (1e-12 and 1e-14), on
/// the native model of the C target: the reference of the integrators of the C and CUDA
/// targets, and the initial states and parameters of their points.
pub fn cell_steppers(sets: &[Vec<(String, f64)>]) -> Vec<sbmlsim_engine::Stepper> {
    steppers(&cell_model(), sets)
}

/// The parameters of the cell model which its 50 parameter sets change, the parameters of a
/// point of its CUDA source.
pub const CELL_POINT_PARAMETERS: [&str; 3] = ["pattern", "protein_ext", "position"];

/// The intervals of the runs of the cell model of the CUDA target: one hour in intervals of 5 s
/// (its time is in minutes), the intervals of a simulation of tissue which couples the cells to
/// transport every 5 s.
pub const CELL_INTERVALS: usize = 720;
pub const CELL_INTERVAL: f64 = 5.0 / 60.0;

/// The interval `k` of the runs of the cell model, `k` intervals of [`CELL_INTERVAL`] from 0.
pub fn cell_bounds(k: usize) -> (f64, f64) {
    (k as f64 * CELL_INTERVAL, (k + 1) as f64 * CELL_INTERVAL)
}

/// The points of the cell model of the CUDA target (its source with the point parameters
/// [`CELL_POINT_PARAMETERS`]) at the start of `steppers` of it, one per stepper: their states
/// and parameters, point by point.
pub fn cell_points(steppers: &[sbmlsim_engine::Stepper]) -> (Vec<f64>, Vec<f64>) {
    let description = steppers[0].description();
    let slots: Vec<usize> = CELL_POINT_PARAMETERS
        .iter()
        .map(|id| {
            description
                .parameters
                .iter()
                .position(|p| p.id == *id)
                .unwrap()
        })
        .collect();
    let states = steppers.iter().flat_map(|s| s.state().to_vec()).collect();
    let parameters = steppers
        .iter()
        .flat_map(|s| slots.iter().map(|&k| s.parameters()[k]).collect::<Vec<_>>())
        .collect();
    (states, parameters)
}

/// `y' = a y^3` with `y(0) = 1`: `y = 1 / sqrt(1 - 2 a t)`, which grows without bound at
/// `t = 1 / (2 a)` for `a > 0`. (Not `blow_up`, `y' = a y^2`, whose solution Rodas3 gives to
/// the rounding at every step, and past the pole too.)
pub fn cubic() -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="cubic"><listOfParameters><parameter id="a" value="-1" constant="true"/><parameter id="y" value="1" constant="false"/></listOfParameters><listOfRules><rateRule variable="y"><math {MATH}><apply><times/><ci>a</ci><ci>y</ci><ci>y</ci><ci>y</ci></apply></math></rateRule></listOfRules></model></sbml>"#
    )
}

/// A stepper of the model `sbml` per parameter set (pre-initialization values), at 1e-12 and
/// 1e-14, on the native model of the C target.
pub fn steppers(sbml: &str, sets: &[Vec<(String, f64)>]) -> Vec<sbmlsim_engine::Stepper> {
    use sbmlsim_abi::{IntegratorSettings, Tolerance};
    use sbmlsim_c::{CModel, Library, generate};
    use std::sync::Arc;

    let source = generate(sbml).unwrap();
    let library = Library::build(&source.code).unwrap();
    let model = CModel::new(library, &source.description).unwrap();
    let description = Arc::new(source.description);
    let settings = IntegratorSettings {
        relative_tolerance: 1e-12,
        absolute_tolerance: Tolerance::Scalar(1e-14),
        ..IntegratorSettings::default()
    };
    sets.iter()
        .map(|set| {
            sbmlsim_engine::Stepper::new(
                Box::new(model.clone()),
                description.clone(),
                settings.clone(),
                set,
                None,
            )
            .unwrap()
        })
        .collect()
}

/// The C++ compiler of the tests of the CUDA target: `$CXX`, else `c++`.
pub fn cxx() -> String {
    std::env::var("CXX").unwrap_or_else(|_| "c++".to_string())
}

/// The floating type `REAL` of a host build of the CUDA target, `f64` (`double`, the default of
/// the source) or `f32` (`float`).
pub trait Real: Copy + Default + Into<f64> {
    /// Its name in C.
    const C: &'static str;
    /// The value nearest `value`.
    fn of(value: f64) -> Self;
}

impl Real for f64 {
    const C: &'static str = "double";
    fn of(value: f64) -> f64 {
        value
    }
}

impl Real for f32 {
    const C: &'static str = "float";
    fn of(value: f64) -> f32 {
        value as f32
    }
}

/// The library of the source of the CUDA target compiled on the host as C++17 with `REAL`
/// defined as `R`, with the flags and the cache of the C target: the loop over the points
/// `<prefix>rodas3_host` and the step attempt `<prefix>rodas3_step_host`.
pub fn cuda_host_library<R: Real>(
    source: &sbmlsim_c::CudaSource,
) -> std::sync::Arc<sbmlsim_c::Library> {
    cuda_host_library_of::<R>(&source.code)
}

/// [`cuda_host_library`] of the code `code`, for instance the sources of several models as one
/// translation unit.
pub fn cuda_host_library_of<R: Real>(code: &str) -> std::sync::Arc<sbmlsim_c::Library> {
    let options = sbmlsim_c::BuildOptions {
        compiler: format!("{} -x c++ -std=c++17", cxx()),
        ..sbmlsim_c::BuildOptions::from_env().unwrap()
    };
    let code = format!("#define REAL {}\n{code}", R::C);
    sbmlsim_c::Library::build_with(&code, &options).unwrap()
}

/// `<prefix>rodas3_host` of a host build, as the source declares it.
type Rodas3Host<R> =
    unsafe extern "C" fn(i64, R, R, *mut R, *const R, *mut R, *mut i32, *mut i32, R, R, i32);
/// `<prefix>rodas3_step_host` of a host build, as the source declares it.
type Rodas3StepHost<R> = unsafe extern "C" fn(R, R, *const R, *const R, *mut R, R, R) -> R;

/// The points of a host build of the CUDA target, every array in the structure of arrays of the
/// kernel (`y[k * n + i]`, `p[k * n + i]`): the states, the parameters, the step each starts the
/// next interval with (0 at first: the estimate of the integrator), the status of the last
/// interval (-1 before the first) and the accepted and rejected step attempts (`steps[2 i]`,
/// `steps[2 i + 1]`) of all intervals.
pub struct CudaPoints<R> {
    pub n: usize,
    pub y: Vec<R>,
    pub p: Vec<R>,
    pub h: Vec<R>,
    pub status: Vec<i32>,
    pub steps: Vec<i32>,
}

impl<R: Real> CudaPoints<R> {
    /// The points of the states `states` and the parameters `parameters` of `source`, each
    /// given point by point (`states[i * N + k]`), rounded to `R`.
    pub fn new(source: &sbmlsim_c::CudaSource, states: &[f64], parameters: &[f64]) -> Self {
        let (n_states, n_parameters) = (source.state_ids.len(), source.parameter_ids.len());
        let n = states.len() / n_states;
        assert_eq!(states.len(), n * n_states);
        assert_eq!(parameters.len(), n * n_parameters);
        let transpose = |values: &[f64], m: usize| {
            let mut out = vec![R::default(); values.len()];
            for i in 0..n {
                for k in 0..m {
                    out[k * n + i] = R::of(values[i * m + k]);
                }
            }
            out
        };
        CudaPoints {
            n,
            y: transpose(states, n_states),
            p: transpose(parameters, n_parameters),
            h: vec![R::default(); n],
            status: vec![-1; n],
            steps: vec![0; 2 * n],
        }
    }

    /// The states of the point `i`.
    pub fn state(&self, i: usize) -> Vec<f64> {
        let n_states = self.y.len() / self.n;
        (0..n_states)
            .map(|k| self.y[k * self.n + i].into())
            .collect()
    }

    /// Integrates every point from `t0` to `t1` with `<prefix>rodas3_host` of `library` at the
    /// tolerances `rtol` and `atol`, with at most `max_steps` step attempts per point; each
    /// starts with its step of the interval before.
    pub fn advance(
        &mut self,
        library: &sbmlsim_c::Library,
        source: &sbmlsim_c::CudaSource,
        (t0, t1): (f64, f64),
        (rtol, atol): (f64, f64),
        max_steps: i32,
    ) {
        assert_eq!(self.y.len(), self.n * source.state_ids.len());
        assert_eq!(self.p.len(), self.n * source.parameter_ids.len());
        // SAFETY: the signature the source writes for the host function with `REAL` `R` (the
        // library is built with it, `cuda_host_library`), every array of its size
        unsafe {
            let host: Rodas3Host<R> = library.symbol(&source.host_function).unwrap();
            host(
                self.n as i64,
                R::of(t0),
                R::of(t1),
                self.y.as_mut_ptr(),
                self.p.as_ptr(),
                self.h.as_mut_ptr(),
                self.status.as_mut_ptr(),
                self.steps.as_mut_ptr(),
                R::of(rtol),
                R::of(atol),
                max_steps,
            );
        }
    }
}

/// One Rodas3 step attempt of one point of the parameters `p` from `(t, y)` with the step `h`
/// (`<prefix>rodas3_step_host` of `library`): the candidate and its scaled error at `rtol` and
/// `atol`.
pub fn cuda_step<R: Real>(
    library: &sbmlsim_c::Library,
    source: &sbmlsim_c::CudaSource,
    (t, h): (R, R),
    y: &[R],
    p: &[R],
    (rtol, atol): (R, R),
) -> (Vec<R>, R) {
    assert_eq!(y.len(), source.state_ids.len());
    assert_eq!(p.len(), source.parameter_ids.len());
    let mut y_new = vec![R::default(); y.len()];
    // SAFETY: the signature the source writes for the step attempt with `REAL` `R`, `y` and
    // `y_new` of the states, `p` of the parameters of a point
    let error = unsafe {
        let step: Rodas3StepHost<R> = library.symbol(&source.step_host_function).unwrap();
        step(t, h, y.as_ptr(), p.as_ptr(), y_new.as_mut_ptr(), rtol, atol)
    };
    (y_new, error)
}

/// The compute capability of the PTX of the tests on a GPU, its digits: `SBMLSIM_CUDA_ARCH`
/// (`sm_<digits>`), else `sm_89` (the RTX 4090). The driver compiles a PTX of `sm_89` for any GPU
/// of compute capability 8.9 or newer; a GPU older than the PTX fails at its load.
///
/// # Panics
///
/// For a value which is not `sm_` and the digits.
pub fn cuda_arch() -> String {
    let arch = std::env::var("SBMLSIM_CUDA_ARCH").unwrap_or_else(|_| "sm_89".to_string());
    match arch.strip_prefix("sm_") {
        Some(digits) if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_alphanumeric()) => {
            digits.to_string()
        }
        _ => panic!("SBMLSIM_CUDA_ARCH is `{arch}`, not `sm_` and the compute capability (sm_89)"),
    }
}

/// nvcc, `$SBMLSIM_NVCC`: the tests on a GPU (ignored by default) fail without it.
pub fn nvcc() -> PathBuf {
    std::env::var_os("SBMLSIM_NVCC")
        .expect("SBMLSIM_NVCC names nvcc: the tests on a GPU need nvcc, NVRTC and a GPU")
        .into()
}

/// A file of the drivers of the tests on a GPU, `crates/c/tests/cuda`: from the manifest of
/// any crate under `crates` which includes this module by path.
pub fn driver_source(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../c/tests/cuda")
        .join(name)
}

/// Runs `command`, which must succeed: its standard output and its standard error.
pub fn run(command: &mut Command) -> (String, String) {
    let output = command
        .output()
        .unwrap_or_else(|e| panic!("{command:?}: {e}"));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "{command:?}: {}\n{stderr}\n{stdout}",
        output.status
    );
    (stdout, stderr)
}

/// The directories of `nvrtc.h` and of `libnvrtc`: under `$SBMLSIM_NVRTC_DIR` where it is set,
/// else next to nvcc (the CUDA install of nvcc as named and as resolved), each install searched
/// in `include` and `targets/<arch>-linux/include` for the header, in `lib64`, `lib`,
/// `lib/<arch>-linux-gnu` and `targets/<arch>-linux/lib` for the library. A failure where they
/// are not found, naming the directories searched: NVRTC is part of every CUDA toolkit.
pub fn nvrtc_dirs() -> (PathBuf, PathBuf) {
    let roots: Vec<PathBuf> = match std::env::var_os("SBMLSIM_NVRTC_DIR") {
        Some(dir) => vec![dir.into()],
        None => {
            let nvcc = nvcc();
            let resolved = fs::canonicalize(&nvcc).unwrap_or_else(|_| nvcc.clone());
            [nvcc, resolved]
                .iter()
                .filter_map(|nvcc| Some(nvcc.parent()?.parent()?.to_path_buf()))
                .collect()
        }
    };
    let arch = std::env::consts::ARCH;
    let mut searched = Vec::new();
    for root in &roots {
        let includes = [
            root.join("include"),
            root.join(format!("targets/{arch}-linux/include")),
        ];
        let libs = [
            root.join("lib64"),
            root.join("lib"),
            root.join(format!("lib/{arch}-linux-gnu")),
            root.join(format!("targets/{arch}-linux/lib")),
        ];
        let include = includes.iter().find(|d| d.join("nvrtc.h").is_file());
        let lib = libs.iter().find(|d| d.join("libnvrtc.so").exists());
        if let (Some(include), Some(lib)) = (include, lib) {
            return (include.clone(), lib.clone());
        }
        searched.extend(
            includes
                .iter()
                .chain(&libs)
                .map(|d| d.display().to_string()),
        );
    }
    panic!(
        "no nvrtc.h with a libnvrtc.so in {}: set SBMLSIM_NVRTC_DIR to the CUDA install with \
         include/nvrtc.h and lib64/libnvrtc.so (or lib, lib/<arch>-linux-gnu, \
         targets/<arch>-linux)",
        searched.join(", ")
    );
}

/// The driver `tests/cuda/nvrtc_compile.c` built in `dir` with the host C compiler (`$CC`, else
/// `cc`) against the NVRTC of [`nvrtc_dirs`]: `<driver> <source> <ptx> [option...]`.
pub fn nvrtc_driver(dir: &Path) -> PathBuf {
    let (include, lib) = nvrtc_dirs();
    let driver = dir.join("nvrtc_compile");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    run(Command::new(cc)
        .args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror"])
        .arg(driver_source("nvrtc_compile.c"))
        .arg(format!("-I{}", include.display()))
        .arg(format!("-L{}", lib.display()))
        .arg(format!("-Wl,-rpath,{}", lib.display()))
        .arg("-lnvrtc")
        .arg("-o")
        .arg(&driver));
    driver
}
