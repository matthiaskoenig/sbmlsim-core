//! The draws of distrib in a scan: every point of a scan is a simulation of its own and draws
//! from the child seed of its flat index, the point 0 from the seed of the scan itself, and a
//! scan of a model with draws needs a seed.

mod common;

use common::{Engine, Model, compile, scan, simulation, values_dimension, variable};
use sbmlsim_abi::draws::child_seed;
use sbmlsim_abi::draws::draw_unit;
use sbmlsim_scan::{ReferencesRequest, Scan, ScanErrorKind, ScanRequest, references_request};

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

/// The decay `x' = -k x` with `p = uniform(2, 4)` drawn in its initial assignment.
fn model() -> Model {
    compile(&format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfParameters><parameter id="p" value="0" constant="true"/><parameter id="k" value="1" constant="true"/><parameter id="x" value="1" constant="false"/></listOfParameters>
<listOfInitialAssignments><initialAssignment symbol="p"><math {MATH}><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol><cn>2</cn><cn>4</cn></apply></math></initialAssignment></listOfInitialAssignments>
<listOfRules><rateRule variable="x"><math {MATH}><apply><times/><apply><minus/><ci>k</ci></apply><ci>x</ci></apply></math></rateRule></listOfRules>
</model></sbml>"#
    ))
}

/// A scan of three points over `k` with the seed `seed`.
fn request(seed: Option<u64>) -> ScanRequest {
    let text = scan(
        &simulation(1.0, 1),
        &[values_dimension("d", r#"{"k": [1, 2, 3]}"#, "{}", 3)],
    );
    let mut request = serde_json::json!({
        "contract": "scan/1",
        "scan": serde_json::Value::Null,
        "settings": sbmlsim_abi::IntegratorSettings::default(),
        "selections": ["time", "x", "p", "k"],
    });
    if let Some(seed) = seed {
        request["seed"] = seed.into();
    }
    let request = serde_json::to_string(&request).unwrap().replacen(
        "\"scan\":null",
        &format!("\"scan\":{text}"),
        1,
    );
    serde_json::from_str(&request).unwrap()
}

/// The values of `p` of every point of a scan, its first time of each.
fn draws_of(model: &Model, seed: u64) -> Vec<f64> {
    let result = Engine::of(model)
        .result(Scan::open(request(Some(seed)), model.description.clone()).unwrap())
        .unwrap();
    let p = variable(&result, "p");
    // every point has the rows of the times 0 and 1, p constant over them
    assert_eq!(p.len(), 6, "{p:?}");
    p.chunks(2)
        .map(|rows| {
            assert_eq!(rows[0].to_bits(), rows[1].to_bits());
            rows[0]
        })
        .collect()
}

#[test]
fn the_points_of_a_scan_draw_their_own() {
    let model = model();
    let p = draws_of(&model, 7);
    let expected: Vec<f64> = (0..3)
        .map(|i| 2.0 + 2.0 * draw_unit(child_seed(7, i), "p__0"))
        .collect();
    assert_eq!(
        p.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        expected.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
    );
    assert!(p[0] != p[1] && p[1] != p[2] && p[0] != p[2], "{p:?}");
    // the point 0 draws from the seed itself
    assert_eq!(p[0], 2.0 + 2.0 * draw_unit(7, "p__0"));
    // the same scan again draws the same, another seed draws others
    assert_eq!(draws_of(&model, 7), p);
    assert_ne!(draws_of(&model, 8)[0], p[0]);
}

#[test]
fn a_block_of_points_draws_as_the_whole_scan() {
    // the seed of a point is the one of its flat index, whatever block of points runs
    let model = model();
    let whole = draws_of(&model, 7);
    let mut block = request(Some(7));
    block.points = Some([1, 3]);
    let result = Engine::of(&model)
        .result(Scan::open(block, model.description.clone()).unwrap())
        .unwrap();
    let p = variable(&result, "p");
    assert_eq!(p.len(), 4, "{p:?}");
    assert_eq!(p[0].to_bits(), whole[1].to_bits());
    assert_eq!(p[2].to_bits(), whole[2].to_bits());
}

#[test]
fn a_scan_of_a_draws_model_needs_a_seed() {
    let model = model();
    let Err(error) = Scan::open(request(None), model.description.clone()) else {
        panic!("a scan without a seed is refused");
    };
    assert_eq!(error.kind, ScanErrorKind::Request, "{error}");
    let message = error.to_string();
    assert!(
        message.contains("p__0") && message.contains("seed"),
        "{message}"
    );
}

#[test]
fn the_references_of_a_draws_model_draw_from_their_seed() {
    let model = model();
    let request = |seed: Option<u64>| -> ReferencesRequest {
        let mut json = serde_json::json!({"contract": "references/1", "targets": ["p"]});
        if let Some(seed) = seed {
            json["seed"] = seed.into();
        }
        serde_json::from_value(json).unwrap()
    };
    let simulation = references_request(&request(Some(7)), &model.description).unwrap();
    assert_eq!(simulation.seed, Some(7));
    let simulation = references_request(&request(None), &model.description).unwrap();
    assert_eq!(simulation.seed, None);
}
