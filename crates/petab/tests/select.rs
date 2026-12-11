//! The selection of a model of a problem (`select/1`): the model space of petab-select, the
//! search of its methods and the criteria of the candidates, natively on the batch, the same on
//! any number of threads, and ask/tell as a page runs it, whose answer is the one of the batch
//! to the bit when it simulates on the same engine.
//!
//! The problem is the one of the test cases 0001 to 0008 of petab-select in PEtab v2
//! (`testdata/petab_select`): x1 produced at the rate k1 and converted into x2 at the rate
//! k2 x1, and a reaction R3 of the rate k3 x1 x2 which the data were generated without. The
//! selected models and their criteria are the expected ones of those test cases.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sbmlsim_abi::{EngineError, SimulationResult};
use sbmlsim_host::{LoadedModel, ModuleCache, NativeCRuntime};
use sbmlsim_petab::select::{
    Choice, Criterion, Method, ModelSpace, SelectAnswer, SelectAsk, SelectAsking, SelectRequest,
    Selection, Stop,
};
use sbmlsim_petab::starts::StartSampling;
use sbmlsim_petab::{Executor, InMemory, Options, PetabProblem, Plan};

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/petab_select")
}

/// The files of the problems, by their names.
fn files() -> InMemory {
    let mut files: InMemory = HashMap::new();
    for entry in std::fs::read_dir(directory()).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        files.insert(name, std::fs::read(&path).unwrap());
    }
    files
}

fn plan_of(yaml: &str) -> Plan {
    let problem = PetabProblem::read(yaml, &files()).unwrap();
    Plan::new(&problem, &Options::default()).unwrap()
}

/// The problem of the noise `sigma_x2` estimated, of the test cases 0001 to 0006.
fn sigma() -> Plan {
    plan_of("problem.yaml")
}

/// The problem of the noise 1, of the test cases 0007 and 0008.
fn unit_noise() -> Plan {
    plan_of("problem_unit_noise.yaml")
}

fn space(name: &str) -> ModelSpace {
    ModelSpace::from_tsv(&std::fs::read_to_string(directory().join(name)).unwrap()).unwrap()
}

fn request(space: ModelSpace, method: Method, criterion: Criterion) -> SelectRequest {
    let mut request = SelectRequest {
        space,
        method,
        criterion,
        ..SelectRequest::default()
    };
    request.fit.starts = 4;
    request.fit.seed = 3;
    request.fit.optimizer.max_iterations = 200;
    request
}

fn selected(answer: &SelectAnswer) -> &sbmlsim_petab::select::Candidate {
    answer.selected_candidate().expect("a model selected")
}

/// Asserts a value to the tolerance of a fit, relative to the size of the value.
fn close(value: f64, expected: f64, label: &str) {
    assert!(
        (value - expected).abs() <= 1e-6 * expected.abs().max(1.0),
        "{label}: {value} and {expected}"
    );
}

#[test]
fn the_model_space_reads_the_table_of_petab_select_and_orders_its_models() {
    let space = space("model_space_subspace.tsv");
    assert_eq!(space.subspaces.len(), 1);
    assert_eq!(space.size(), 18);
    let models = space.models();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(&ids[..4], ["M1-000", "M1-001", "M1-010", "M1-011"]);
    assert_eq!(ids[17], "M1-221");
    assert_eq!(
        models[9].parameters,
        [
            ("k1".to_string(), Choice::Fixed(0.2)),
            ("k2".to_string(), Choice::Fixed(0.1)),
            ("k3".to_string(), Choice::Estimate)
        ]
    );
    let space = space_of_rows();
    assert_eq!(space.size(), 8);
    assert_eq!(space.models()[3].id, "M1_3-000");
    // a list of subspaces in JSON, its parameters in their order, a value alone or a list
    let request: SelectRequest = serde_json::from_str(
        r#"{"contract": "select/1", "space": [{"id": "M", "parameters": {"k3": [0, "estimate"],
            "k1": "estimate", "k2": 0.1}}], "method": "exhaustive", "criterion": "BIC"}"#,
    )
    .unwrap();
    assert_eq!(request.method, Method::BruteForce);
    assert_eq!(request.criterion, Criterion::Bic);
    let models = request.space.models();
    assert_eq!(models.len(), 2);
    assert_eq!(models[1].id, "M-100");
    assert_eq!(
        models[1].parameters[0],
        ("k3".to_string(), Choice::Estimate)
    );
    // the text of the table in JSON
    let text = std::fs::read_to_string(directory().join("model_space.tsv")).unwrap();
    let request: SelectRequest =
        serde_json::from_value(serde_json::json!({ "space": text })).unwrap();
    assert_eq!(request.space, space_of_rows());
    // and back: the space writes as its subspaces
    let written = serde_json::to_value(&request.space).unwrap();
    assert_eq!(
        written[3]["parameters"]["k1"],
        serde_json::json!(["estimate"])
    );
}

fn space_of_rows() -> ModelSpace {
    space("model_space.tsv")
}

#[test]
fn a_request_out_of_bounds_is_refused_before_anything_is_fitted() {
    let plan = sigma();
    let refused = |request: &SelectRequest| Selection::new(&plan, request).unwrap_err().to_string();
    let base = request(space_of_rows(), Method::Forward, Criterion::Aic);
    let mut other = base.clone();
    other.contract = Some("select/2".into());
    assert!(refused(&other).contains("select/1"));
    let mut large = base.clone();
    large.max_models = Some(7);
    assert!(refused(&large).contains("more than the 7 of max_models"));
    let mut start = base.clone();
    start.start = Some("M9-000".into());
    assert!(refused(&start).contains("no model of the space"));
    let mut brute = base.clone();
    brute.method = Method::BruteForce;
    brute.start = Some("M1_0-000".into());
    assert!(refused(&brute).contains("no start model"));
    let mut threshold = base.clone();
    threshold.threshold = -1.0;
    assert!(refused(&threshold).contains("threshold"));
    let mut starts = base.clone();
    starts.fit.starts = 0;
    assert!(refused(&starts).contains("at least one start"));
    let unknown = request(
        ModelSpace::from_tsv("model_subspace_id\tk9\nM\t0;estimate\n").unwrap(),
        Method::Forward,
        Criterion::Aic,
    );
    assert!(refused(&unknown).contains("k9, which is no parameter"));
    let empty = request(ModelSpace::default(), Method::Forward, Criterion::Aic);
    assert!(refused(&empty).contains("no model"));
    assert!(
        ModelSpace::from_tsv("model_subspace_id\tk1\nM\t0;maybe\n")
            .unwrap_err()
            .to_string()
            .contains("'maybe'")
    );
    // more than one start needs finite bounds to draw in
    let mut files = files();
    files.insert(
        "parameters.tsv".into(),
        b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate
k1\t0\tinf\t0.2\ttrue
k2\t0\t1\t0.1\ttrue
k3\t0\t1\t0\ttrue
sigma_x2\t1e-05\t1000\t0.15\ttrue
"
        .to_vec(),
    );
    let unbounded = Plan::new(
        &PetabProblem::read("problem.yaml", &files).unwrap(),
        &Options::default(),
    )
    .unwrap();
    let error = Selection::new(&unbounded, &base).unwrap_err().to_string();
    assert!(
        error.contains("the parameter k1 has a bound which is not finite"),
        "{error}"
    );
    let mut one = base.clone();
    one.fit.starts = 1;
    assert!(Selection::new(&unbounded, &one).is_ok());
}

#[test]
fn the_starts_of_the_candidates_are_drawn_as_the_starts_of_a_fit() {
    // k1 of an infinite bound and a prior: its starts are drawn from the prior
    let mut files = files();
    files.insert(
        "parameters.tsv".into(),
        b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters
k1\t0\tinf\t0.2\ttrue\tlog-normal\t-1.6;0.5
k2\t0\t1\t0.1\ttrue\t\t
k3\t0\t1\t0\ttrue\t\t
sigma_x2\t1e-05\t1000\t0.15\ttrue\t\t
"
        .to_vec(),
    );
    let plan = Plan::new(
        &PetabProblem::read("problem.yaml", &files).unwrap(),
        &Options::default(),
    )
    .unwrap();
    let mut request = request(space_of_rows(), Method::BruteForce, Criterion::Aic);
    request.fit.starts = 4;
    assert!(Selection::new(&plan, &request).is_err());
    request.fit.sampling = StartSampling::Prior;
    let mut selection = Selection::new(&plan, &request).unwrap();
    let tasks = selection.ask().unwrap().unwrap();
    // the model which estimates every parameter starts at the starts of a fit of its plan, from
    // the same seed: one number of the stream per parameter of the table and start
    let full = tasks
        .iter()
        .find(|task| task.plan.estimated().len() == 4)
        .unwrap();
    let drawn = full
        .plan
        .draw_starts(3, request.fit.seed, StartSampling::Prior)
        .unwrap();
    assert_eq!(full.starts[1..], drawn[..]);
    // and a parameter starts at the same values in every candidate which estimates it
    let k2 = |task: &sbmlsim_petab::select::Task| {
        let at = task
            .plan
            .estimated()
            .iter()
            .position(|&k| task.plan.parameters[k].id == "k2");
        at.map(|j| {
            task.starts[1..]
                .iter()
                .map(|start| start[j])
                .collect::<Vec<_>>()
        })
    };
    let columns: Vec<_> = tasks.iter().filter_map(k2).collect();
    assert!(columns.len() > 1);
    assert!(columns.iter().all(|column| *column == columns[0]));
    // the draws of k1 follow its prior: positive and unbounded above
    let j = 0;
    assert!(full.starts[1..].iter().all(|start| start[j] > 0.0));
}

/// The test case 0001: the fit and the AIC of a single model.
#[test]
fn a_single_candidate_has_the_criteria_of_petab_select() {
    let executor = Executor::new(sigma()).unwrap();
    let space = ModelSpace::from_tsv("model_subspace_id\tk1\tk2\tk3\nM1_1\t0.2\t0.1\t0\n").unwrap();
    let answer = executor
        .select(&request(space, Method::BruteForce, Criterion::Aic), 2)
        .unwrap();
    assert_eq!(answer.stop, Stop::Exhausted);
    let best = selected(&answer);
    assert_eq!(best.id, "M1_1-000");
    assert_eq!(best.estimated, ["sigma_x2"]);
    assert_eq!(
        (best.n_estimated, best.n_measurements, best.n_priors),
        (1, 6, 0)
    );
    close(best.objective, -4.087_702_752_023_436, "NLLH");
    close(best.criteria.aic, -6.175_405_504_046_871, "AIC");
    // the objective is flat at the optimum: its parameter agrees to the tolerance of the fit
    assert!((best.x[0] / 0.122_429_203_130_361_42 - 1.0).abs() < 1e-3);
    assert_eq!(best.runs.len(), 4);
    assert_eq!(answer.ranking.len(), 1);
    assert_eq!(answer.ranking[0].weight, 1.0);
}

/// The test case 0002: forward by the AIC from the virtual initial model.
#[test]
fn forward_selection_recovers_the_model_without_the_reaction_r3() {
    let executor = Executor::new(sigma()).unwrap();
    let answer = executor
        .select(
            &request(space_of_rows(), Method::Forward, Criterion::Aic),
            4,
        )
        .unwrap();
    let best = selected(&answer);
    assert_eq!(best.id, "M1_3-000");
    assert_eq!(best.estimated, ["k1", "sigma_x2"]);
    close(best.objective, -4.352_662_995_581_719, "NLLH");
    close(best.criteria.aic, -4.705_325_991_163_438, "AIC");
    assert_eq!(answer.stop, Stop::NoImprovement);
    // the steps of petab-select: the model of no estimated parameter of the space, the three
    // of one, then the two of two which estimate k1, neither better
    let steps: Vec<Vec<&str>> = answer
        .steps
        .iter()
        .map(|step| step.candidates.iter().map(String::as_str).collect())
        .collect();
    assert_eq!(
        steps,
        [
            vec!["M1_0-000"],
            vec!["M1_1-000", "M1_2-000", "M1_3-000"],
            vec!["M1_5-000", "M1_6-000"]
        ]
    );
    assert_eq!(answer.steps[1].best.as_deref(), Some("M1_3-000"));
    assert!(answer.steps[1].accepted);
    assert!(!answer.steps[2].accepted);
    assert_eq!(
        answer.candidates[1].predecessor.as_deref(),
        Some("M1_0-000")
    );
    assert_eq!(answer.candidates.len(), 6);
    // the ranking: by the AIC, the weights of the ranked candidates sum to 1
    assert_eq!(answer.ranking[0].id, "M1_3-000");
    assert_eq!(answer.ranking[0].delta, 0.0);
    let total: f64 = answer.ranking.iter().map(|row| row.weight).sum();
    assert!((total - 1.0).abs() < 1e-12);
    assert!(
        answer
            .ranking
            .windows(2)
            .all(|w| w[0].criterion <= w[1].criterion)
    );
}

/// The test case 0003: brute force by the BIC over a subspace of 18 models.
#[test]
fn a_brute_force_search_fits_every_model_of_the_space() {
    let executor = Executor::new(sigma()).unwrap();
    let answer = executor
        .select(
            &request(
                space("model_space_subspace.tsv"),
                Method::BruteForce,
                Criterion::Bic,
            ),
            4,
        )
        .unwrap();
    assert_eq!(answer.candidates.len(), 18);
    assert_eq!(answer.steps.len(), 1);
    assert_eq!(answer.stop, Stop::Exhausted);
    let best = selected(&answer);
    assert_eq!(best.id, "M1-110");
    close(best.objective, -4.087_702_752_022_770_4, "NLLH");
    close(best.criteria.bic, -6.383_646_034_817_486, "BIC");
}

/// The test case 0004: backward by the AICc from the virtual initial model.
#[test]
fn backward_selection_recovers_the_model_without_the_reaction_r3() {
    let executor = Executor::new(sigma()).unwrap();
    let answer = executor
        .select(
            &request(space_of_rows(), Method::Backward, Criterion::Aicc),
            4,
        )
        .unwrap();
    let best = selected(&answer);
    assert_eq!(best.id, "M1_3-000");
    close(best.criteria.aicc, -0.705_325_991_189_724_3, "AICc");
    assert_eq!(answer.steps[0].candidates, ["M1_7-000"]);
    assert_eq!(
        answer.steps[1].candidates,
        ["M1_4-000", "M1_5-000", "M1_6-000"]
    );
}

/// The test case 0006: forward from the models of the nominal values, which is best.
#[test]
fn forward_selection_stops_at_a_start_no_candidate_improves() {
    let executor = Executor::new(sigma()).unwrap();
    let mut request = request(
        space("model_space_nominal.tsv"),
        Method::Forward,
        Criterion::Aic,
    );
    let answer = executor.select(&request, 4).unwrap();
    assert_eq!(selected(&answer).id, "M1_0-000");
    close(
        selected(&answer).criteria.aic,
        -6.175_405_504_046_878_5,
        "AIC",
    );
    assert_eq!(answer.stop, Stop::NoImprovement);
    assert_eq!(answer.steps.len(), 2);
    // a start model given, and a limit of the steps
    request.start = Some("M1_3-000".into());
    request.max_steps = Some(1);
    let answer = executor.select(&request, 4).unwrap();
    assert_eq!(answer.steps.len(), 1);
    assert_eq!(answer.steps[0].candidates, ["M1_3-000"]);
    assert_eq!(answer.stop, Stop::MaxSteps);
    assert_eq!(answer.selected.as_deref(), Some("M1_3-000"));
}

/// The test cases 0007 and 0008: the noise 1, where the model of no estimated parameter is
/// selected, evaluated and not fitted.
#[test]
fn a_candidate_which_estimates_nothing_is_evaluated() {
    let executor = Executor::new(unit_noise()).unwrap();
    for (method, criterion) in [
        (Method::Forward, Criterion::Aic),
        (Method::Backward, Criterion::Aicc),
    ] {
        let answer = executor
            .select(
                &request(space("model_space_unit_noise.tsv"), method, criterion),
                4,
            )
            .unwrap();
        let best = selected(&answer);
        assert_eq!(best.id, "M1_0-000", "{method:?}");
        assert_eq!(best.n_estimated, 0);
        assert!(best.runs.is_empty() && best.x.is_empty());
        close(best.objective, 5.558_597_930_767_597, "NLLH");
        close(
            best.criteria.get(criterion),
            11.117_195_861_535_194,
            "criterion",
        );
    }
}

#[test]
fn a_selection_is_the_same_on_any_number_of_threads() {
    let executor = Executor::new(sigma()).unwrap();
    let request = request(space_of_rows(), Method::Forward, Criterion::Aic);
    let mut one = executor.select(&request, 1).unwrap();
    let mut four = executor.select(&request, 4).unwrap();
    one.seconds = 0.0;
    four.seconds = 0.0;
    assert_eq!(
        serde_json::to_string(&one).unwrap(),
        serde_json::to_string(&four).unwrap()
    );
}

#[test]
fn a_selection_reads_back_from_a_store_of_results_to_the_bit() {
    use sbmlsim_petab::results::{Identity, Results, SELECT};
    let plan = unit_noise();
    let executor = Executor::new(plan.clone()).unwrap();
    let answer = executor
        .select(
            &request(
                space("model_space_unit_noise.tsv"),
                Method::Forward,
                Criterion::Aicc,
            ),
            2,
        )
        .unwrap();
    let mut store = Results::new(Identity::of(&plan));
    store.push(SELECT, None, &answer).unwrap();
    let read = Results::from_json(&store.to_json()).unwrap();
    let again: SelectAnswer = read.get(SELECT, None).unwrap().unwrap();
    // every double to the bit
    assert_eq!(format!("{again:?}"), format!("{answer:?}"));
}

/// The models of a plan loaded as the executor loads them.
fn models(plan: &Plan) -> Vec<Arc<LoadedModel>> {
    let runtime = NativeCRuntime::new(None, ModuleCache::Default).unwrap();
    (0..plan.models.len())
        .map(|k| {
            Arc::new(
                runtime
                    .load_document(&plan.models[k].document, &[])
                    .unwrap(),
            )
        })
        .collect()
}

/// A selection driven ask/tell, its simulations run on the native engine one after the other,
/// as a page drives it.
fn asked(plan: &Plan, request: &SelectRequest) -> SelectAnswer {
    let models = models(plan);
    let mut instances: Vec<_> = models
        .iter()
        .map(|model| model.instantiate_native().unwrap())
        .collect();
    let mut asking = SelectAsking::new(plan, request).unwrap();
    loop {
        match asking.ask().unwrap() {
            SelectAsk::Simulate(simulations) => {
                let results: Vec<Result<SimulationResult, EngineError>> = simulations
                    .iter()
                    .map(|simulation| instances[simulation.model].simulate(&simulation.request))
                    .collect();
                asking.tell(results).unwrap();
            }
            SelectAsk::Done(answer) => return *answer,
        }
    }
}

#[test]
fn the_selection_of_a_page_is_the_one_of_the_batch_to_the_bit() {
    for (plan, request) in [
        (
            sigma(),
            request(space_of_rows(), Method::Forward, Criterion::Aic),
        ),
        (
            sigma(),
            request(space_of_rows(), Method::Backward, Criterion::Bic),
        ),
        (
            unit_noise(),
            request(
                space("model_space_unit_noise.tsv"),
                Method::BruteForce,
                Criterion::Aicc,
            ),
        ),
    ] {
        let mut native = Executor::new(plan.clone())
            .unwrap()
            .select(&request, 3)
            .unwrap();
        let page = asked(&plan, &request);
        native.seconds = 0.0;
        assert_eq!(
            serde_json::to_string(&page).unwrap(),
            serde_json::to_string(&native).unwrap(),
            "{:?}",
            request.method
        );
    }
}

#[test]
fn the_selection_asks_and_is_told_in_turn() {
    let plan = sigma();
    let mut asking = SelectAsking::new(
        &plan,
        &request(space_of_rows(), Method::Forward, Criterion::Aic),
    )
    .unwrap();
    let SelectAsk::Simulate(simulations) = asking.ask().unwrap() else {
        panic!("a selection which simulates nothing");
    };
    assert!(!simulations.is_empty());
    assert!(asking.ask().unwrap_err().to_string().contains("not told"));
    assert!(
        asking
            .tell(Vec::new())
            .unwrap_err()
            .to_string()
            .contains("was told 0")
    );
}
