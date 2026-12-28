//! The designs of a scan (`design/1`) against the oracle fixtures of sbmlsim 0.56
//! (`testdata/sampling/designs.json`) and, for the designs whose generator changed, against the
//! properties of their draws.
//!
//! - The deterministic designs (`local`, `sobol`, `fast`, `morris`, `fit_repeats`) give the record
//!   of sbmlsim (`Design.to_dict()` with `generator`), its labels and its values: the bits where
//!   sbmlsim computes with the same operations (the steps of `local`, the unit cubes of the
//!   samplers of sbmlsim-core, the values of `fit_repeats`), 4 units in the last place where a
//!   distribution computes a transcendental function.
//! - The designs of a fit give the record of sbmlsim and its deterministic parts: the density of
//!   a profile and its draws at given probabilities (4 units in the last place).
//! - The designs which sbmlsim 0.56 drew with the generators of numpy (`random`, `lhs`,
//!   `population`, the draws of `fit_parameters`, `profile_parameters` and
//!   `posterior_parameters`) draw from the streams of sbmlsim-core: their records are the ones of
//!   sbmlsim, their errors its errors, and their points are held to their statistics (one point per
//!   stratum of a hypercube, the rank correlation of Iman and Conover and of the copula within a
//!   tolerance of the asked one, the mean and the covariance of the normal draws) and to the hashes
//!   of their bits, natively and in wasm32-wasip1.

mod common;

use common::{Tally, cases, compare, datum, hash, hex, hexes, number, numbers, rule_of};
use serde_json::{Map, Value, json};

use sbmlsim_sampling::design::{DesignOutput, GENERATOR, design, unit_cube};
use sbmlsim_sampling::fit::{draw_profile, profile_density};
use sbmlsim_sampling::{Datum, SamplingError};

const DESIGNS: &str = include_str!("../../../testdata/sampling/designs.json");

fn case_named(name: &str) -> Value {
    cases(DESIGNS)
        .into_iter()
        .find(|case| case["case"] == name)
        .unwrap_or_else(|| panic!("no case {name}"))
}

/// The rank tolerance of `FisherInformation` of sbmlsim, which the fixtures were computed with.
const RANK_TOLERANCE: f64 = 1e-10;

/// The arguments of a case without the given keys.
fn without(arguments: &Value, keys: &[&str]) -> Value {
    let mut map = arguments.as_object().cloned().unwrap_or_default();
    for key in keys {
        map.remove(*key);
    }
    Value::Object(map)
}

/// The request `design/1` of a case of `designs.json`, as the host builds it of the arguments
/// of the function of sbmlsim.
fn request(case: &Value) -> Value {
    let name = case["case"].as_str().unwrap();
    let input = &case["input"];
    let arguments = &input["arguments"];
    if name.starts_with("local") {
        // the references are the engine's (`references_request`), which fails on the first
        // target the model has not; the reference of `a` of `domains.xml` is 2
        let references = if name == "local_unknown_target" {
            json!({"a": 2.0})
        } else {
            input["references"].clone()
        };
        return json!({
            "method": "local",
            "targets": input["targets"],
            "options": {"delta": input["delta"]},
            "references": references,
            "domains": input["domains"],
        });
    }
    if name.starts_with("population") {
        let mut options = json!({"n": arguments["n"], "function": input["function"]});
        if let Some(method) = arguments.get("method") {
            options["method"] = method.clone();
        }
        return json!({
            "method": "population",
            "distributions": input["covariates"],
            "options": options,
            "seed": arguments["seed"],
        });
    }
    if name.starts_with("fit_parameters") {
        let matrix = &input["matrix"];
        let (sigma2, rank) = fisher_statistics(matrix, input["n_data"].as_u64().unwrap());
        let mut options = json!({
            "n": arguments["n"],
            "opid": "op",
            "sid": "best",
            "alpha": 0.95,
            "pids": input["pids"],
            "scales": input["scales"],
            "values": input["values"],
            "units": input["units"],
            "defaults": input["targets"],
            "information": matrix,
            "sigma2": sigma2,
            "rank": rank,
            "n_data": input["n_data"],
            "scaled": true,
        });
        if let Some(targets) = arguments.get("targets") {
            options["targets"] = targets.clone();
        }
        return json!({"method": "fit_parameters", "options": options, "seed": arguments["seed"]});
    }
    if name.starts_with("profile_parameters") {
        return json!({
            "method": "profile_parameters",
            "options": {
                "n": arguments["n"],
                "opid": "op",
                "alpha": 0.95,
                "sid": "best",
                "profiles": [profile_entry(input)],
            },
            "seed": arguments["seed"],
        });
    }
    if name.starts_with("posterior_parameters") {
        return json!({
            "method": "posterior_parameters",
            "options": {
                "n": arguments["n"],
                "opid": "op",
                "sid": "best",
                "method": "laplace",
                "objective": "posterior",
                "pids": input["pids"],
                "scales": input["scales"],
                "values": input["values"],
                "units": input["units"],
                "defaults": input["targets"],
                "covariance": input["covariance"],
            },
            "seed": arguments["seed"],
        });
    }
    if name.starts_with("fit_repeats") {
        let sets: Vec<Value> = input["sets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| json!({"sid": s["sid"], "cost": s["cost"], "values": s["values"]}))
            .collect();
        let units = input["sets"]
            .get(0)
            .map_or(json!({}), |first| first["units"].clone());
        let mut options = json!({
            "size": arguments["size"],
            "sets": sets,
            "units": units,
            "defaults": input["targets_of_parameters"],
        });
        if let Some(targets) = arguments.get("targets") {
            options["targets"] = targets.clone();
        }
        return json!({"method": "fit_repeats", "options": options});
    }
    // a design of distributions: `random`, `lhs`, `sobol`, `fast`, `morris`; the cases of the
    // checks of the distributions call `sobol` with the arguments in the input
    let (method, arguments) = match input.get("method") {
        Some(method) => (method.clone(), arguments.clone()),
        None => (json!("sobol"), without(input, &["distributions"])),
    };
    let mut request = json!({
        "method": method,
        "distributions": input["distributions"],
        "options": without(&arguments, &["seed", "correlation"]),
        "references": input.get("references").cloned().unwrap_or(json!({})),
    });
    if let Some(seed) = arguments.get("seed") {
        request["seed"] = seed.clone();
    }
    if let Some(correlation) = arguments.get("correlation") {
        request["correlation"] = correlation.clone();
    }
    request
}

/// The entry of the profile of a case of `profile_parameters`, as the host builds it of the
/// profile, its parameter and the fitted parameter set.
fn profile_entry(input: &Value) -> Value {
    json!({
        "pid": input["pid"],
        "values": input["values"],
        "costs": input["costs"],
        "converged": input["converged"],
        "index_optimum": input["index_optimum"],
        "ci_lower": input["ci_lower"],
        "ci_upper": input["ci_upper"],
        "bounds": input["bounds"],
        "scale": input["scale"],
        "unit": null,
        "value": 1.0,
        "target": input["pid"],
    })
}

/// `sigma2` and the rank of the Fisher information of the fixtures (cost 1, the variance of the
/// residuals of a fit of least squares), as the host reads them of `FisherInformation`.
fn fisher_statistics(matrix: &Value, n: u64) -> (Value, usize) {
    let rows = matrix.as_array().unwrap();
    let k = rows.len();
    let flat: Vec<f64> = rows.iter().flat_map(numbers).collect();
    let eigenvalues = sbmlsim_stats::linalg::eigvalsh(&flat, k).unwrap();
    let largest = eigenvalues[0];
    let rank = if largest > 0.0 {
        eigenvalues
            .iter()
            .filter(|&&v| v > RANK_TOLERANCE * largest)
            .count()
    } else {
        0
    };
    let dof = n as i64 - k as i64;
    let sigma2 = if dof <= 0 {
        json!("nan")
    } else {
        json!(2.0 / dof as f64)
    };
    (sigma2, rank)
}

/// The values of a design by their target, as bits.
fn value_bits(output: &DesignOutput) -> Value {
    let map: Map<String, Value> = output
        .values
        .iter()
        .map(|(target, q)| (target.clone(), hexes(&q.values)))
        .collect();
    Value::Object(map)
}

/// The record of a case: `Design.to_dict()` of sbmlsim and the generator.
fn expected_record(case: &Value) -> Value {
    let mut record = case["output"]["dimension"]["design"].clone();
    record["generator"] = json!(GENERATOR);
    record
}

/// The labels of a case as the design gives them: `None` for the default labels `0..n`.
fn expected_labels(case: &Value) -> Option<Vec<String>> {
    let labels = case["output"]["dimension"]["labels"].as_array()?;
    if labels.iter().all(Value::is_number) {
        return None;
    }
    Some(
        labels
            .iter()
            .map(|l| l.as_str().unwrap().to_owned())
            .collect(),
    )
}

/// Compares the error of a case with the one of sbmlsim, class and message.
fn check_error(case: &Value, outcome: &Result<DesignOutput, SamplingError>) {
    let name = &case["case"];
    match outcome {
        Err(error) => assert_eq!(
            json!({"type": error.kind.name(), "message": error.message}),
            case["error"],
            "{name}"
        ),
        Ok(output) => panic!("{name}: {:?} instead of the error", output.record),
    }
}

/// The input of a case read with the order of its dictionaries, which `serde_json::Value`
/// sorts: the order of the distributions is the order of the columns of the unit cube.
fn ordered_input(name: &str) -> Datum {
    let fixture: Datum = serde_json::from_str(DESIGNS).expect("a fixture");
    let Some(Datum::List(cases)) = fixture.get("cases") else {
        panic!("no cases")
    };
    cases
        .iter()
        .find(|case| case.get("case") == Some(&Datum::Text(name.into())))
        .and_then(|case| case.get("input"))
        .cloned()
        .expect("an input")
}

/// The design of a case.
fn run_design(case: &Value) -> Result<DesignOutput, SamplingError> {
    let mut request = datum(&request(case));
    let input = ordered_input(case["case"].as_str().unwrap());
    let distributions = input
        .get("distributions")
        .or_else(|| input.get("covariates"))
        .cloned();
    if let (Datum::Map(fields), Some(distributions)) = (&mut request, distributions) {
        for (key, value) in fields.iter_mut() {
            if key == "distributions" {
                *value = distributions.clone();
            }
        }
    }
    // serde_json reads the integer 2**64 as a float, python gives the int
    if case["case"] == "sobol_seed_too_large"
        && let Datum::Map(fields) = &mut request
    {
        for (key, value) in fields.iter_mut() {
            if key == "seed" {
                *value = Datum::Int(1_i128 << 64);
            }
        }
    }
    design(&request)
}

/// The cases of the deterministic designs: record, labels, values under the rule of the case and
/// the unit cube in bits; the errors.
#[test]
fn the_deterministic_designs_give_the_records_values_and_errors_of_sbmlsim() {
    let mut tally = Tally::default();
    let mut failures = Vec::new();
    let mut checked = 0;
    for case in cases(DESIGNS) {
        let name = case["case"].as_str().unwrap();
        let deterministic = ["local", "sobol", "fast", "morris", "fit_repeats"]
            .iter()
            .any(|prefix| name.starts_with(prefix));
        if !deterministic {
            continue;
        }
        checked += 1;
        let outcome = run_design(&case);
        if !case["error"].is_null() {
            check_error(&case, &outcome);
            tally.errors += 1;
            continue;
        }
        let output = outcome.unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(output.record.to_json(), expected_record(&case), "{name}");
        assert_eq!(output.labels, expected_labels(&case), "{name}");
        // the values: the bits of `local` and `fit_repeats` (arithmetic and given numbers), the
        // rule of the case of the designs of the samplers (a distribution's transcendentals)
        let rule = if name.starts_with("local") || name.starts_with("fit_repeats") {
            None
        } else {
            rule_of(&case["compare"], "values")
        };
        compare(
            &value_bits(&output),
            &case["output"]["values"],
            rule,
            &format!("{name}.values"),
            &mut tally,
            &mut failures,
        );
        // the units of the values, a quantity of a relative distribution the unit of its reference
        for (target, q) in &output.values {
            let expected = &case["output"]["dimension"]["values"][target];
            assert_eq!(
                expected.is_object(),
                q.unit.is_some(),
                "{name}: the unit of {target}"
            );
        }
        if let Some(cube) = case["output"].get("unit_cube") {
            let d = output.values.len();
            let points = unit_cube(&output.record, d).unwrap();
            compare(
                &hexes(&points),
                &Value::Array(
                    cube.as_array()
                        .unwrap()
                        .iter()
                        .flat_map(|row| row.as_array().unwrap().clone())
                        .collect(),
                ),
                None,
                &format!("{name}.unit_cube"),
                &mut tally,
                &mut failures,
            );
        }
        tally.cases += 1;
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!("deterministic designs: {checked} cases, {tally:?}");
    assert_eq!(checked, 37);
}

#[test]
fn a_clamped_step_of_a_local_design_is_reported() {
    let output = run_design(&case_named("local_clamped_to_the_domains_of_the_model")).unwrap();
    assert_eq!(output.warnings.len(), 1, "{:?}", output.warnings);
    assert!(
        output.warnings[0].starts_with(
            "The steps of 4 of the 8 targets of the local design 'local' were clamped to the \
             domain of their target: 'a' [0, 2.1] (2.1, 1.8), "
        ),
        "{}",
        output.warnings[0]
    );
    let outside = run_design(&case_named("local_reference_outside_the_domain")).unwrap();
    assert_eq!(outside.warnings.len(), 2, "{:?}", outside.warnings);
    assert_eq!(
        outside.warnings[1],
        "The reference of 2 of the 2 targets of the local design 'local' lies outside the \
         domain of its target, so the design is one-sided or does not move it: 'b' 3 of \
         [3.5, 4], 'c' 4 of [0, 3.9]."
    );
}

/// The designs which drew with the generators of numpy: their records and their errors.
#[test]
fn the_designs_of_the_changed_generators_give_the_records_and_errors_of_sbmlsim() {
    let mut checked = 0;
    for case in cases(DESIGNS) {
        let name = case["case"].as_str().unwrap();
        let changed = ["random", "lhs", "population"]
            .iter()
            .any(|prefix| name.starts_with(prefix));
        if !changed {
            continue;
        }
        let outcome = run_design(&case);
        // the errors of the function of a population are the host's, which calls it
        let host = [
            "population_no_mapping",
            "population_covariate_as_target",
            "population_wrong_length",
        ];
        if host.contains(&name) {
            assert!(outcome.is_ok(), "{name}: {outcome:?}");
            continue;
        }
        checked += 1;
        if !case["error"].is_null() {
            check_error(&case, &outcome);
            continue;
        }
        let output = outcome.unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let input = &case["input"];
        let arguments = &input["arguments"];
        let n = arguments["n"].as_u64().unwrap() as usize;
        let record = output.record.to_json();
        assert_eq!(record["generator"], GENERATOR, "{name}");
        assert_eq!(record["options"]["n"], arguments["n"], "{name}");
        assert_eq!(record["options"]["seed"], arguments["seed"], "{name}");
        if name.starts_with("population") {
            assert_eq!(record["method"], "population");
            assert_eq!(record["distributions"], input["covariates"]);
            let Some(Datum::Map(ordered)) = ordered_input(name).get("covariates").cloned() else {
                panic!("{name}: no covariates")
            };
            let covariates: Vec<String> = ordered.into_iter().map(|(k, _)| k).collect();
            assert_eq!(record["options"]["covariates"], json!(covariates));
            assert_eq!(record["options"]["function"], input["function"]);
            assert_eq!(
                record["options"]["method"],
                arguments.get("method").cloned().unwrap_or(json!("random"))
            );
            assert_eq!(record["options"]["correlation"], Value::Null);
            assert!(output.values.is_empty(), "{name}");
            assert_eq!(output.coordinates.len(), covariates.len(), "{name}");
            for (_, q) in &output.coordinates {
                assert_eq!(q.values.len(), n);
            }
        } else {
            assert_eq!(record["method"], input["method"]);
            assert_eq!(record["distributions"], input["distributions"]);
            assert_eq!(
                record["options"]["correlation"],
                arguments.get("correlation").cloned().unwrap_or(Value::Null),
                "{name}"
            );
            assert_eq!(record["references"], input["references"], "{name}");
            for (_, q) in &output.values {
                assert_eq!(q.values.len(), n);
                assert!(q.values.iter().all(|v| v.is_finite()), "{name}");
            }
            // the unit cube of the record is the cube of the design: its values again
            let d = output.values.len();
            let cube = unit_cube(&output.record, d).unwrap();
            assert_eq!(cube.len(), n * d);
        }
    }
    assert_eq!(checked, 19);
}

/// The designs of a fit: the record, the deterministic parts, the errors.
#[test]
fn the_designs_of_a_fit_give_the_records_and_errors_of_sbmlsim() {
    let mut tally = Tally::default();
    let mut failures = Vec::new();
    let mut checked = 0;
    for case in cases(DESIGNS) {
        let name = case["case"].as_str().unwrap();
        let fit = [
            "fit_parameters",
            "profile_parameters",
            "posterior_parameters",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix));
        if !fit {
            continue;
        }
        checked += 1;
        let outcome = run_design(&case);
        if !case["error"].is_null() {
            check_error(&case, &outcome);
            continue;
        }
        let output = outcome.unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(output.record.to_json(), expected_record(&case), "{name}");
        assert_eq!(output.labels, None, "{name}");
        let n = case["input"]["arguments"]["n"].as_u64().unwrap() as usize;
        // the keys of the fixture as JSON objects read them, sorted
        let targets: Vec<&String> = case["output"]["units"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        let mut found: Vec<&String> = output.values.iter().map(|(t, _)| t).collect();
        found.sort();
        assert_eq!(found, targets, "{name}");
        for (_, q) in &output.values {
            assert_eq!(q.values.len(), n);
            assert!(q.values.iter().all(|v| v.is_finite()), "{name}");
        }
        if name.starts_with("profile") {
            let entry = datum(&profile_entry(&case["input"]));
            let (x, density) = profile_density(&entry).unwrap();
            let u = numbers(&case["input"]["u"]);
            let rule = rule_of(&case["compare"], "x");
            for (key, values) in [("x", &x), ("density", &density)] {
                compare(
                    &hexes(values),
                    &case["output"][key],
                    rule,
                    &format!("{name}.{key}"),
                    &mut tally,
                    &mut failures,
                );
            }
            // the draws of the density of sbmlsim, arithmetic and a square root: the bits (the
            // density found differs in the last places of numpy's log10 and exp, which the
            // inversion near a zero of the space of the scale amplifies)
            let bits = |key: &str| -> Vec<f64> {
                case["output"][key]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|h| common::from_hex(h.as_str().unwrap()))
                    .collect()
            };
            let draws = draw_profile(&bits("x"), &bits("density"), &u).unwrap();
            compare(
                &hexes(&draws),
                &case["output"]["draws_at_u"],
                None,
                &format!("{name}.draws_at_u"),
                &mut tally,
                &mut failures,
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!("designs of a fit: {checked} cases, {tally:?}");
    assert_eq!(checked, 19);
}

// The statistics of the draws of the changed generators.

/// The ranks of a column, 0 the smallest.
fn ranks(column: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..column.len()).collect();
    order.sort_by(|&a, &b| column[a].total_cmp(&column[b]));
    let mut ranks = vec![0.0; column.len()];
    for (rank, &i) in order.iter().enumerate() {
        ranks[i] = rank as f64;
    }
    ranks
}

/// The Pearson correlation of two columns.
fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        sab += (x - ma) * (y - mb);
        saa += (x - ma) * (x - ma);
        sbb += (y - mb) * (y - mb);
    }
    sab / (saa * sbb).sqrt()
}

/// The Spearman rank correlation of two columns.
fn spearman(a: &[f64], b: &[f64]) -> f64 {
    pearson(&ranks(a), &ranks(b))
}

/// The design of a request of distributions with a uniform distribution of the unit interval per
/// target, so the values are the points of the unit cube.
fn uniform_request(
    method: &str,
    d: usize,
    n: usize,
    seed: u64,
    correlation: Option<&[f64]>,
) -> Datum {
    let mut distributions = Map::new();
    for k in 0..d {
        distributions.insert(
            format!("x{k}"),
            json!({"type": "Uniform", "lower": 0.0, "upper": 1.0, "relative": null}),
        );
    }
    let correlation =
        correlation.map(|c| Value::Array(c.chunks(d).map(|row| json!(row)).collect()));
    datum(&json!({
        "method": method,
        "distributions": distributions,
        "options": {"n": n},
        "seed": seed,
        "correlation": correlation,
    }))
}

fn columns(output: &DesignOutput) -> Vec<Vec<f64>> {
    output
        .values
        .iter()
        .map(|(_, q)| q.values.clone())
        .collect()
}

/// Every one of the `n` strata of every column holds one point.
fn assert_stratified(columns: &[Vec<f64>], what: &str) {
    for (j, column) in columns.iter().enumerate() {
        let n = column.len();
        let mut strata: Vec<usize> = column.iter().map(|&x| (x * n as f64) as usize).collect();
        strata.sort_unstable();
        assert_eq!(strata, (0..n).collect::<Vec<_>>(), "{what}: column {j}");
    }
}

const TARGET: [f64; 9] = [1.0, 0.5, 0.2, 0.5, 1.0, -0.3, 0.2, -0.3, 1.0];

#[test]
fn a_latin_hypercube_has_one_point_per_stratum_with_and_without_a_correlation() {
    for (n, seed) in [(1, 1), (7, 2), (64, 3), (500, 4)] {
        let plain = design(&uniform_request("lhs", 3, n, seed, None)).unwrap();
        assert_stratified(&columns(&plain), &format!("lhs n={n}"));
        if n > 3 {
            let correlated = design(&uniform_request("lhs", 3, n, seed, Some(&TARGET))).unwrap();
            assert_stratified(&columns(&correlated), &format!("correlated lhs n={n}"));
        }
    }
    // the review focus: a correlated hypercube of n = targets + 1, the fewest points it takes
    for seed in 0..50 {
        let output = design(&uniform_request("lhs", 3, 4, seed, Some(&TARGET))).unwrap();
        assert_stratified(&columns(&output), &format!("lhs n=4 seed={seed}"));
    }
}

#[test]
fn iman_conover_gives_the_asked_rank_correlation() {
    // the rank correlation of Iman and Conover on 2000 points: within 0.03 of the asked one (the
    // method holds the van der Waerden scores to the correlation, the ranks of the values follow
    // them; their known bias is below 0.01 at this size)
    let n = 2000;
    let output = design(&uniform_request("lhs", 3, n, 7, Some(&TARGET))).unwrap();
    let c = columns(&output);
    for (i, j) in [(0, 1), (0, 2), (1, 2)] {
        let rho = spearman(&c[i], &c[j]);
        let target = TARGET[i * 3 + j];
        assert!(
            (rho - target).abs() < 0.03,
            "lhs ({i}, {j}): {rho} instead of {target}"
        );
    }
    // the mean over seeds of a small hypercube: within 0.05 of the asked one
    for n in [16, 50] {
        let mut sums = [0.0; 3];
        let seeds = 200;
        for seed in 0..seeds {
            let c = columns(&design(&uniform_request("lhs", 3, n, seed, Some(&TARGET))).unwrap());
            for (k, (i, j)) in [(0, 1), (0, 2), (1, 2)].into_iter().enumerate() {
                sums[k] += spearman(&c[i], &c[j]);
            }
        }
        for (k, (i, j)) in [(0, 1), (0, 2), (1, 2)].into_iter().enumerate() {
            let mean = sums[k] / seeds as f64;
            let target = TARGET[i * 3 + j];
            assert!(
                (mean - target).abs() < 0.05,
                "lhs n={n} ({i}, {j}): {mean} instead of {target}"
            );
        }
    }
}

#[test]
fn the_copula_of_a_random_design_gives_the_asked_rank_correlation() {
    let n = 4000;
    let output = design(&uniform_request("random", 3, n, 11, Some(&TARGET))).unwrap();
    let c = columns(&output);
    for (i, j) in [(0, 1), (0, 2), (1, 2)] {
        let rho = spearman(&c[i], &c[j]);
        let target = TARGET[i * 3 + j];
        // the standard error of a rank correlation of 4000 points is below 0.016
        assert!(
            (rho - target).abs() < 0.05,
            "random ({i}, {j}): {rho} instead of {target}"
        );
    }
    // without a correlation the columns are uniform and independent
    let plain = columns(&design(&uniform_request("random", 2, n, 12, None)).unwrap());
    for column in &plain {
        let mean = column.iter().sum::<f64>() / n as f64;
        assert!((mean - 0.5).abs() < 0.02, "{mean}");
        assert!(column.iter().all(|&x| (0.0..1.0).contains(&x)));
    }
    assert!(spearman(&plain[0], &plain[1]).abs() < 0.05);
}

#[test]
fn a_population_of_a_hypercube_has_one_covariate_per_stratum() {
    let request = datum(&json!({
        "method": "population",
        "distributions": {
            "u": {"type": "Uniform", "lower": 0.0, "upper": 1.0, "relative": null},
            "w": {"type": "Uniform", "lower": 0.0, "upper": 1.0, "relative": null},
        },
        "options": {"n": 40, "method": "lhs", "function": "m:f"},
        "seed": 5,
    }));
    let output = design(&request).unwrap();
    let c: Vec<Vec<f64>> = output
        .coordinates
        .iter()
        .map(|(_, q)| q.values.clone())
        .collect();
    assert_stratified(&c, "population lhs");
}

#[test]
fn the_draws_of_the_designs_of_a_fit_have_the_mean_and_the_covariance_of_their_normal() {
    // fit_parameters of the case `fit_parameters`: the draws of 20000 points in the space of the
    // optimizer (log10) have the mean of the fitted values and the covariance sigma2 (J'J)^-1
    let mut case = case_named("fit_parameters_linear");
    case["input"]["arguments"]["n"] = json!(20000);
    let output = run_design(&case).unwrap();
    let c = columns(&output);
    let covariance = [
        0.02 * 900.0 / 350_000.0,
        -0.02 * 100.0 / 350_000.0,
        0.02 * 400.0 / 350_000.0,
    ];
    let means = [1.0, 10.0];
    let n = c[0].len() as f64;
    let m: Vec<f64> = c.iter().map(|col| col.iter().sum::<f64>() / n).collect();
    for k in 0..2 {
        assert!(
            (m[k] - means[k]).abs() < 4.0 * (covariance[2 * k] / n).sqrt(),
            "mean {k}: {}",
            m[k]
        );
    }
    let cov = |a: usize, b: usize| {
        c[a].iter()
            .zip(&c[b])
            .map(|(x, y)| (x - m[a]) * (y - m[b]))
            .sum::<f64>()
            / (n - 1.0)
    };
    for (found, wanted) in [
        (cov(0, 0), covariance[0]),
        (cov(0, 1), covariance[1]),
        (cov(1, 1), covariance[2]),
    ] {
        assert!(
            (found - wanted).abs() < 0.05 * covariance[0].max(covariance[2]),
            "{found} {wanted}"
        );
    }
    // a rank deficient information draws in its constrained direction only: k1 / k2 is fixed
    let mut deficient = case_named("fit_parameters_rank_deficient");
    deficient["input"]["arguments"]["n"] = json!(200);
    let output = run_design(&deficient).unwrap();
    assert!(
        output.warnings[0]
            .starts_with("The Fisher information of 'op' constrains 1 of 2 directions")
    );
    let c = columns(&output);
    for (a, b) in c[0].iter().zip(&c[1]) {
        assert!((b / a - 10.0).abs() < 1e-9, "{a} {b}");
    }
    // posterior_parameters: the mean of the log10 of p1 and the mean of p2
    let mut posterior = case_named("posterior_parameters");
    posterior["input"]["arguments"]["n"] = json!(20000);
    let c = columns(&run_design(&posterior).unwrap());
    let n = c[0].len() as f64;
    let log_mean = c[0].iter().map(|x| x.log10()).sum::<f64>() / n;
    assert!(
        (log_mean - 1.2_f64.log10()).abs() < 4.0 * (0.01 / n).sqrt(),
        "{log_mean}"
    );
    let mean = c[1].iter().sum::<f64>() / n;
    assert!((mean - 2.0).abs() < 4.0 * (0.04 / n).sqrt(), "{mean}");
    // sample_parameters: the samples of the host, thinned evenly, in the units of the model
    let sample = |n: usize| {
        design(&datum(&json!({
            "method": "sample_parameters",
            "options": {
                "n": n, "opid": "op", "sid": "best", "method": "nuts",
                "objective": "posterior", "pids": ["p1", "p2"], "scales": ["LOG10", "LINEAR"],
                "values": [10.0, 2.0], "units": ["mM", null], "defaults": ["k1", "p2"],
                "draws": [[0.0, 1.0], [1.0, 2.0], [2.0, 3.0], [3.0, 4.0], [4.0, 5.0], [5.0, 6.0]],
            },
        })))
    };
    let output = sample(6).unwrap();
    assert_eq!(
        columns(&output),
        vec![
            vec![1.0, 10.0, 100.0, 1e3, 1e4, 1e5],
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
        ]
    );
    assert_eq!(output.values[0].0, "k1");
    assert_eq!(output.values[0].1.unit.as_deref(), Some("mM"));
    let record = output.record.to_json();
    assert_eq!(record["method"], "sample_parameters");
    assert_eq!(record["options"]["samples"], 6);
    assert_eq!(columns(&sample(3).unwrap())[1], vec![2.0, 4.0, 6.0]);
    assert_eq!(columns(&sample(1).unwrap())[1], vec![4.0]);
    assert_eq!(
        sample(7).unwrap_err().message,
        "The posterior of 'op' has 6 samples, fewer than the 7 points of the design."
    );
    // profile_parameters: the draws follow the profile density, the median at the optimum of a
    // symmetric profile
    let mut profile = case_named("profile_parameters_closed");
    profile["input"]["arguments"]["n"] = json!(4001);
    let mut values = columns(&run_design(&profile).unwrap()).remove(0);
    values.sort_by(f64::total_cmp);
    assert!((values[2000].log10()).abs() < 0.02, "{}", values[2000]);
}

#[test]
fn a_record_without_the_generator_of_sbmlsim_core_has_no_unit_cube() {
    let output = design(&uniform_request("lhs", 2, 8, 1, None)).unwrap();
    let mut record = output.record.to_json();
    record.as_object_mut().unwrap().remove("generator");
    let error = unit_cube(&datum(&record), 2).unwrap_err();
    assert_eq!(
        error.message,
        "The record of the design 'lhs' was written by sbmlsim 0.56 or earlier, whose points of \
         the unit cube come from the generators of numpy and scipy; read it with sbmlsim 0.56 to \
         recreate them."
    );
    // a record of a sampler of sbmlsim-core: the same cube with and without the field
    let sobol = run_design(&case_named("sobol")).unwrap();
    let mut old = sobol.record.to_json();
    old.as_object_mut().unwrap().remove("generator");
    assert_eq!(
        unit_cube(&datum(&old), 5).unwrap(),
        unit_cube(&sobol.record, 5).unwrap()
    );
    // the cube of a record of another method
    let local = run_design(&case_named("local")).unwrap();
    assert_eq!(
        unit_cube(&local.record, 3).unwrap_err().message,
        "The points of the design 'local' do not follow from its record; the methods which do \
         are sobol, fast, morris, random, lhs."
    );
}

#[test]
fn a_design_needs_a_seed_and_takes_every_seed_of_64_bits() {
    let mut request = uniform_request("random", 1, 4, 1, None).to_json();
    request.as_object_mut().unwrap().remove("seed");
    let error = design(&datum(&request)).unwrap_err();
    assert_eq!(
        error.message,
        "A design of sbmlsim-core draws from its seed: the host draws the seed of `seed=None` \
         and gives it."
    );
    request["seed"] = json!(u64::MAX);
    let output = design(&datum(&request)).unwrap();
    assert_eq!(output.record.to_json()["options"]["seed"], json!(u64::MAX));
}

#[test]
fn an_unknown_field_or_method_is_refused() {
    let error = design(&datum(&json!({"method": "nope"}))).unwrap_err();
    assert_eq!(
        error.message,
        "The method of a design is one of local, random, lhs, sobol, fast, morris, population, \
         fit_parameters, profile_parameters, posterior_parameters, sample_parameters, fit_repeats, \
         not 'nope'."
    );
    let error = design(&datum(&json!({"method": "lhs", "speed": 1}))).unwrap_err();
    assert_eq!(error.kind.name(), "TypeError");
    let mut request = uniform_request("lhs", 1, 4, 1, None).to_json();
    request["options"]["levels"] = json!(3);
    let error = design(&datum(&request)).unwrap_err();
    assert_eq!(error.message, "The design 'lhs' has no option 'levels'.");
}

/// The bits of the draws of every design of the changed generators and of the values of the
/// deterministic designs, whose distributions compute transcendental functions.
fn generator_bits() -> Vec<f64> {
    let mut values = Vec::new();
    for (method, n, correlation) in [
        ("random", 16, None),
        ("random", 16, Some(&TARGET[..])),
        ("lhs", 16, None),
        ("lhs", 4, Some(&TARGET[..])),
        ("lhs", 32, Some(&TARGET[..])),
    ] {
        let output = design(&uniform_request(method, 3, n, 9, correlation)).unwrap();
        values.extend(columns(&output).concat());
    }
    for name in [
        "population_lhs",
        "fit_parameters",
        "posterior_parameters",
        "profile_parameters_closed",
        "sobol",
        "fast",
        "morris",
        "local_clamped_to_the_domains_of_the_model",
    ] {
        let output = run_design(&case_named(name)).unwrap();
        values.extend(columns(&output).concat());
        values.extend(
            output
                .coordinates
                .iter()
                .flat_map(|(_, q)| q.values.clone()),
        );
    }
    values
}

#[test]
fn the_draws_have_the_same_bits_on_every_target() {
    let values = generator_bits();
    let found = hash(&values);
    println!("hash: {found:#018x}");
    assert_eq!(found, 0x86bd_65a9_5cd6_b97b);
    // a number of the hash is a double of a value, as the fixtures write them
    let _ = (hex(values[0]), number(&json!(1.0)));
}
