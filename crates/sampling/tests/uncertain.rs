//! The moments of the distribution of an uncertain value against sbmlsim 0.56
//! (`testdata/sampling/uncertain.json`): the mean and the standard deviation of every uncertain
//! value in the unit of its value, within the rule of the case (the closed forms of a normal and
//! a log-normal distribution within 4 units in the last place, the integrals of the other
//! distributions, which sbmlsim computed with `scipy.integrate.quad`, within 1e-9 relative).

mod common;

use common::{cases, datum, from_hex, hash, ulps};
use serde_json::{Value, json};

use sbmlsim_sampling::Distribution;
use sbmlsim_sampling::uncertain::moments;

const UNCERTAIN: &str = include_str!("../../../testdata/sampling/uncertain.json");

#[test]
fn every_moment_is_the_one_of_sbmlsim() {
    let (mut checked, mut largest) = (0, 0.0_f64);
    let mut bits = Vec::new();
    for case in cases(UNCERTAIN) {
        let name = case["case"].as_str().unwrap();
        let output = &case["output"];
        if output.is_null() {
            continue;
        }
        let distribution =
            Distribution::from_datum(&datum(&output["to_dict"]["distribution"])).unwrap();
        let unit = output["unit"].as_str();
        let found = moments(&distribution, unit).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(found.warnings, Vec::<String>::new(), "{name}");
        let (mean, sd) = (found.mean, found.sd);
        bits.extend([mean, sd]);
        let rule = &case["compare"]["default"];
        for (found, wanted) in [(mean, &output["mean"]), (sd, &output["sd"])] {
            let wanted = from_hex(wanted.as_str().unwrap());
            match rule["rule"].as_str().unwrap() {
                "rtol" => {
                    let relative = ((found - wanted) / wanted).abs();
                    largest = largest.max(relative);
                    assert!(
                        relative <= rule["rtol"].as_f64().unwrap(),
                        "{name}: {found:e} instead of {wanted:e} ({relative:e})"
                    );
                }
                "ulps" => assert!(
                    ulps(found, wanted) <= rule["ulps"].as_u64().unwrap(),
                    "{name}: {found:e} instead of {wanted:e}"
                ),
                _ => assert_eq!(found.to_bits(), wanted.to_bits(), "{name}"),
            }
        }
        checked += 1;
    }
    println!("largest relative difference of an integral {largest:e}");
    assert_eq!(checked, 21);
    // the same bits natively and in wasm
    assert_eq!(hash(&bits), 0x7d28_78e8_93a0_62c5);
}

#[test]
fn the_moments_of_an_empirical_and_a_fixed_distribution_are_exact() {
    let empirical = Distribution::from_datum(&datum(
        &json!({"type": "Empirical", "values": [8.0, 10.0, 10.0, 12.0]}),
    ))
    .unwrap();
    let (mean, sd) = moments(&empirical, None).map(|m| (m.mean, m.sd)).unwrap();
    assert!(
        (mean - 10.0).abs() < 1e-12 && (sd - 2.0_f64.sqrt()).abs() < 1e-12,
        "{mean} {sd}"
    );
    let fixed = Distribution::from_datum(&datum(&json!({"type": "Fixed", "value": 3.0}))).unwrap();
    let fixed = moments(&fixed, None).unwrap();
    assert_eq!((fixed.mean, fixed.sd), (3.0, 0.0));
}

#[test]
fn a_relative_distribution_has_no_moments() {
    let relative: Value = json!({"type": "Normal", "mean": null, "sd": null, "cv": 0.2});
    let distribution = Distribution::from_datum(&datum(&relative)).unwrap();
    assert!(moments(&distribution, None).is_err());
}
