//! The store of results (`results/1`): the answers of a fit, a profile and a sampling read back
//! to the bit, every double which is not finite included; the identity of the problem, the
//! digest of its files, the same on disk and in memory; and the stores the hosts write, the
//! fixtures of `testdata/results` which python and JavaScript read as well.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sbmlsim_fit::Settings;
use sbmlsim_petab::analyses::{ProfileRequest, Profiles};
use sbmlsim_petab::results::{
    ENSEMBLE, EnsemblePrediction, FIT, Identity, PROFILE, Results, SAMPLE, Tree,
};
use sbmlsim_petab::sample::{Method, NutsSettings, SampleAnswer, SampleSettings};
use sbmlsim_petab::starts::{FitRuns, StartSampling};
use sbmlsim_petab::{Executor, InMemory, Options, PetabProblem, Plan};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn conversion_files() -> InMemory {
    let directory = root().join("docs/demo/conversion");
    let mut files: InMemory = HashMap::new();
    for entry in std::fs::read_dir(&directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        files.insert(name, std::fs::read(&path).unwrap());
    }
    files
}

fn plan_of(yaml: &str, files: &InMemory) -> Plan {
    let problem = PetabProblem::read(yaml, files).unwrap();
    Plan::new(&problem, &Options::default()).unwrap()
}

/// The JSON of a value as a store writes it, every double to the bit.
fn bits<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(&Tree::of(value).unwrap()).unwrap()
}

#[test]
fn the_answers_of_the_analyses_read_back_to_the_bit() {
    let plan = plan_of("problem.yaml", &conversion_files());
    let starts = plan.fit_starts(3, 1, StartSampling::Uniform).unwrap();
    let executor = Executor::new(plan).unwrap();
    let settings = Settings {
        max_iterations: 30,
        ..Settings::default()
    };
    let mut fit = executor.fit_runs(&starts, &settings, 2, false).unwrap();
    // a run which failed: an infinite objective and cost
    fit.runs[2].objective = f64::INFINITY;
    fit.runs[2].cost = f64::INFINITY;
    fit.runs[2].error = Some("the engine broke".to_string());
    let x = fit.best().unwrap().x.clone();
    let profiles = executor
        .profile_likelihood(&x, &ProfileRequest::default(), 2)
        .unwrap();
    let sample = executor
        .sample(
            std::slice::from_ref(&x),
            &SampleSettings {
                method: Method::AdaptiveMetropolis,
                samples: 50,
                seed: 3,
                ..SampleSettings::default()
            },
        )
        .unwrap();
    let mut results = Results::new(Identity::of(executor.plan()));
    results.push(FIT, None, &fit).unwrap();
    results
        .push(PROFILE, Some("at the best fit"), &profiles)
        .unwrap();
    results.push(SAMPLE, None, &sample).unwrap();
    // the chains of the No-U-Turn sampler, with what it reports of them
    let nuts = executor
        .sample(
            std::slice::from_ref(&x),
            &SampleSettings {
                method: Method::Nuts,
                samples: 20,
                seed: 3,
                nuts: Some(NutsSettings {
                    chains: 2,
                    tune: 20,
                    ..NutsSettings::default()
                }),
                ..SampleSettings::default()
            },
        )
        .unwrap();
    assert!(nuts.chains.nuts.is_some());
    results.push(SAMPLE, Some("nuts"), &nuts).unwrap();
    let text = results.to_json();
    let read = Results::from_json(&text).unwrap();
    assert_eq!(read.problem, Identity::of(executor.plan()));
    assert_eq!(read.check(executor.plan()).unwrap(), None);
    let fit_read: FitRuns = read.get(FIT, None).unwrap().unwrap();
    assert_eq!(bits(&fit_read), bits(&fit));
    assert_eq!(fit_read.runs[2].objective, f64::INFINITY);
    let profiles_read: Profiles = read.get(PROFILE, Some("at the best fit")).unwrap().unwrap();
    assert_eq!(bits(&profiles_read), bits(&profiles));
    assert!(read.get::<Profiles>(PROFILE, Some("elsewhere")).is_none());
    let sample_read: SampleAnswer = read.get(SAMPLE, None).unwrap().unwrap();
    assert_eq!(bits(&sample_read), bits(&sample));
    let nuts_read: SampleAnswer = read.get(SAMPLE, Some("nuts")).unwrap().unwrap();
    assert_eq!(bits(&nuts_read), bits(&nuts));
    assert_eq!(nuts_read.chains.nuts, nuts.chains.nuts);
    // the whole store again is the same text
    assert_eq!(read.to_json(), text);
    // the samples are columns of base64: about 10.7 bytes per double of a chain
    let doubles = 2 * 51 * 2 * 2;
    assert!(text.len() < 40 * doubles + 20_000, "{} bytes", text.len());
}

#[test]
fn every_double_reads_back_as_it_was() {
    let payload = f64::from_bits(0x7ff8_0000_dead_beef);
    let specials = vec![
        f64::NAN,
        payload,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -0.0,
        5e-324,
        f64::MAX,
        1.0,
    ];
    let identity = Identity {
        digest: "sha256:0".to_string(),
        engine: "0.0.0".to_string(),
        parameters: vec![],
    };
    let mut results = Results::new(identity);
    let nested = vec![vec![vec![1.5, f64::NAN], vec![-0.0, 2.0]]; 3];
    let ragged = vec![vec![1.0], vec![2.0, f64::INFINITY]];
    let mixed: Vec<Option<f64>> = vec![Some(f64::NEG_INFINITY), None, Some(1.0)];
    results.push("specials", None, &specials).unwrap();
    results.push("scalar", None, &f64::NEG_INFINITY).unwrap();
    results.push("nested", None, &nested).unwrap();
    results.push("ragged", None, &ragged).unwrap();
    results.push("mixed", None, &mixed).unwrap();
    results.push("empty", None, &Vec::<f64>::new()).unwrap();
    let text = results.to_json();
    let read = Results::from_json(&text).unwrap();
    let back: Vec<f64> = read.get("specials", None).unwrap().unwrap();
    assert_eq!(
        back.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
        specials.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
    );
    let scalar: f64 = read.get("scalar", None).unwrap().unwrap();
    assert_eq!(scalar, f64::NEG_INFINITY);
    let back: Vec<Vec<Vec<f64>>> = read.get("nested", None).unwrap().unwrap();
    assert_eq!(bits(&back), bits(&nested));
    let back: Vec<Vec<f64>> = read.get("ragged", None).unwrap().unwrap();
    assert_eq!(bits(&back), bits(&ragged));
    let back: Vec<Option<f64>> = read.get("mixed", None).unwrap().unwrap();
    assert_eq!(back[0], Some(f64::NEG_INFINITY));
    assert_eq!(back[1], None);
    let back: Vec<f64> = read.get("empty", None).unwrap().unwrap();
    assert!(back.is_empty());
    // the shapes of the encoded arrays
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let entry = |k: usize| &value["entries"][k]["value"];
    assert!(entry(0)["f64"].is_string() && entry(0).get("shape").is_none());
    assert_eq!(entry(1)["shape"], serde_json::json!([]));
    assert_eq!(entry(2)["shape"], serde_json::json!([3, 2, 2]));
    assert!(entry(3).is_array());
}

#[test]
fn a_store_of_another_contract_or_wrong_columns_is_refused() {
    for (text, expected) in [
        (
            r#"{"contract": "results/2", "problem": {}, "entries": []}"#,
            "results/2",
        ),
        (r#"{"problem": {}, "entries": []}"#, "no contract"),
        (
            r#"{"contract": "results/1", "problem": {"digest": "", "engine": "", "parameters": []},
                "entries": [{"kind": "x", "value": {"f64": "AAAA"}}]}"#,
            "no whole doubles",
        ),
        (
            r#"{"contract": "results/1", "problem": {"digest": "", "engine": "", "parameters": []},
                "entries": [{"kind": "x", "value": {"f64": "AAAAAAAAAAA=", "shape": [2]}}]}"#,
            "holds 2 doubles",
        ),
        (
            r#"{"contract": "results/1", "problem": {"digest": "", "engine": "", "parameters": []},
                "entries": [{"kind": "x", "value": {"f64": "!"}}]}"#,
            "no base64",
        ),
    ] {
        let error = Results::from_json(text).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn the_digest_of_a_problem_is_the_one_of_its_files() {
    let files = conversion_files();
    let plan = plan_of("problem.yaml", &files);
    assert!(plan.digest.starts_with("sha256:") && plan.digest.len() == 7 + 64);
    // the same files in a directory and under another name of the YAML file
    let on_disk =
        PetabProblem::from_path(root().join("docs/demo/conversion/problem.yaml")).unwrap();
    assert_eq!(on_disk.digest, plan.digest);
    let mut moved: InMemory = HashMap::new();
    for (name, bytes) in &files {
        let name = if name == "problem.yaml" {
            "dir/renamed.yaml".to_string()
        } else {
            format!("dir/{name}")
        };
        moved.insert(name, bytes.clone());
    }
    assert_eq!(plan_of("dir/renamed.yaml", &moved).digest, plan.digest);
    // the files of a checkout of Windows, whose lines end in `\r\n`
    let windows: InMemory = files
        .iter()
        .map(|(name, bytes)| {
            let text = String::from_utf8(bytes.clone())
                .unwrap()
                .replace('\n', "\r\n");
            (name.clone(), text.into_bytes())
        })
        .collect();
    assert_eq!(plan_of("problem.yaml", &windows).digest, plan.digest);
    // a changed measurement is another problem, which a store of it refuses
    let mut changed = files.clone();
    let measurements = changed.get_mut("measurements.tsv").unwrap();
    let last = measurements.len() - 2;
    measurements[last] = if measurements[last] == b'1' {
        b'2'
    } else {
        b'1'
    };
    let other = plan_of("problem.yaml", &changed);
    assert_ne!(other.digest, plan.digest);
    let store = Results::new(Identity::of(&plan));
    let error = store.check(&other).unwrap_err().to_string();
    assert!(error.contains("not of this one"), "{error}");
    // a store of another engine is the problem's, and says so
    let mut older = Results::new(Identity::of(&plan));
    older.problem.engine = "0.1.0".to_string();
    let mismatch = older.check(&plan).unwrap().unwrap();
    assert_eq!(mismatch.stored, "0.1.0");
}

/// The stores python and a page wrote (`testdata/results`, see `python/tests/test_results.py`
/// and `js/test/results.test.mjs`) are stores of the problem there, whose answers Rust reads as
/// its own types and whose starts are the ones Rust draws.
#[test]
fn the_stores_of_python_and_of_a_page_are_read_as_answers_of_rust() {
    let directory = root().join("testdata/results");
    let read = PetabProblem::from_path(directory.join("problem/problem.yaml")).unwrap();
    let plan = Plan::new(&read, &Options::default()).unwrap();
    let starts = plan.fit_starts(3, 1, StartSampling::Prior).unwrap();
    for name in ["python.json", "javascript.json"] {
        let text = std::fs::read_to_string(directory.join(name)).unwrap();
        let store = Results::from_json(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        // a fixture of an earlier engine is of this problem still
        store.check(&plan).unwrap_or_else(|e| panic!("{name}: {e}"));
        let fit: FitRuns = store.get(FIT, None).unwrap().unwrap();
        let drawn: Vec<Vec<f64>> = fit.runs.iter().map(|run| run.start.clone()).collect();
        assert_eq!(bits(&drawn), bits(&starts), "{name}");
        let profiles: Profiles = store.get(PROFILE, None).unwrap().unwrap();
        assert_eq!(profiles.parameters, ["k1", "k2"], "{name}");
        let sample: SampleAnswer = store.get(SAMPLE, None).unwrap().unwrap();
        assert_eq!(sample.chains.chains[0].x.len(), 31, "{name}");
        let ensemble: EnsemblePrediction = store.get(ENSEMBLE, None).unwrap().unwrap();
        assert_eq!(ensemble.members, 3, "{name}");
        let curve = &ensemble.curves[0];
        assert!(curve.time.len() >= 12, "{name}");
        assert_eq!(curve.prediction.median.len(), curve.time.len(), "{name}");
        assert!(ensemble.curves[0].observation.is_some(), "{name}");
        let opaque = &store
            .entries
            .iter()
            .find(|entry| entry.kind == "opaque")
            .unwrap()
            .value;
        let specials: Vec<f64> = match opaque {
            Tree::Map(fields) => fields
                .iter()
                .find(|(key, _)| key == "specials")
                .unwrap()
                .1
                .read()
                .unwrap(),
            other => panic!("{name}: {other:?}"),
        };
        let expected = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -0.0,
            5e-324,
            f64::MAX,
            0.1,
        ];
        assert_eq!(bits(&specials), bits(&expected.to_vec()), "{name}");
        // written by Rust and read again, every entry is the same
        let again = Results::from_json(&store.to_json()).unwrap();
        assert_eq!(bits(&again.entries), bits(&store.entries), "{name}");
    }
}
