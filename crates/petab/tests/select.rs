//! The selection of a model of a problem (`select/1`): the model space of petab-select, the
//! search of its methods and the criteria of the candidates, natively on the batch, the same on
//! any number of threads, and ask/tell as a page runs it, whose answer is the one of the batch
//! to the bit when it simulates on the same engine.
//!
//! The problem is the one of the test cases 0001 to 0008 of petab-select in PEtab v2
//! (`testdata/petab_select`): x1 produced at the rate k1 and converted into x2 at the rate
//! k2 x1, and a reaction R3 of the rate k3 x1 x2 which the data were generated without. The
//! selected models and their criteria are the expected ones of those test cases. The test case
//! 0009, FAMoS on the acetylation motifs of Blasi et al. 2016, is in `petab_select/famos`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sbmlsim_abi::{EngineError, SimulationResult};
use sbmlsim_host::{LoadedModel, ModuleCache, NativeCRuntime};
use sbmlsim_petab::select::{
    Choice, Criterion, Famos, Method, ModelSpace, Move, SelectAnswer, SelectAsk, SelectAsking,
    SelectRequest, Selection, Start, StartModel, Stop,
};
use sbmlsim_petab::starts::StartSampling;
use sbmlsim_petab::{Executor, InMemory, Options, PetabProblem, Plan};

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/petab_select")
}

/// The files of the problems, by their paths relative to the directory.
fn files() -> InMemory {
    fn read(files: &mut InMemory, directory: &Path, prefix: &str) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let name = format!("{prefix}{}", path.file_name().unwrap().to_string_lossy());
            if path.is_dir() {
                read(files, &path, &format!("{name}/"));
            } else {
                files.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut files: InMemory = HashMap::new();
    read(&mut files, &directory(), "");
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
    large.method = Method::BruteForce;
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
    asked_with(plan, &[], request)
}

/// [`asked`] of a selection of several problems, their models numbered one after the other.
fn asked_with(plan: &Plan, others: &[(String, Plan)], request: &SelectRequest) -> SelectAnswer {
    let mut instances: Vec<_> = std::iter::once(plan)
        .chain(others.iter().map(|(_, plan)| plan))
        .flat_map(models)
        .map(|model| model.instantiate_native().unwrap())
        .collect();
    let mut asking = SelectAsking::with_problems(plan, others, request).unwrap();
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

fn space_of_text(text: &str) -> ModelSpace {
    ModelSpace::from_tsv(text).unwrap()
}

fn read(name: &str) -> String {
    std::fs::read_to_string(directory().join(name)).unwrap()
}

#[test]
fn a_model_of_the_space_is_found_by_its_id() {
    let space = space("model_space_subspace.tsv");
    assert_eq!(
        space.subspaces[0].petab_yaml.as_deref(),
        Some("problem.yaml")
    );
    assert_eq!(space.problems(), ["problem.yaml"]);
    assert_eq!(space.parameters(), ["k1", "k2", "k3"]);
    let model = space.model("M1-221").unwrap();
    assert_eq!(model, space.models()[17]);
    assert!(space.model("M1-231").is_none());
    assert!(space.model("M1-22").is_none());
    assert!(space.model("M2-000").is_none());
    // the indices of a parameter of more than 10 values are separated by dots
    let values: Vec<String> = (0..12).map(|k| k.to_string()).collect();
    let wide = space_of_text(&format!(
        "model_subspace_id\tk1\tk2\nW\t{}\t0;estimate\n",
        values.join(";")
    ));
    assert_eq!(wide.models()[23].id, "W-11.1");
    assert_eq!(
        wide.model("W-11.1").unwrap().parameters[0].1,
        Choice::Fixed(11.0)
    );
    // a subspace names its problem in JSON as well
    let request: SelectRequest = serde_json::from_value(serde_json::json!({
        "space": [{"id": "M", "petab_yaml": "other.yaml", "parameters": {"k1": [0, "estimate"]}}],
    }))
    .unwrap();
    assert_eq!(request.space.problems(), ["other.yaml"]);
}

#[test]
fn a_stepwise_search_ends_at_a_step_of_more_models_than_max_models() {
    let executor = Executor::new(sigma()).unwrap();
    let mut request = request(space_of_rows(), Method::Forward, Criterion::Aic);
    request.max_models = Some(2);
    let answer = executor.select(&request, 2).unwrap();
    // the first step fits M1_0, the second would fit three
    assert_eq!(answer.steps.len(), 1);
    assert_eq!(answer.stop, Stop::MaxModels);
    assert_eq!(answer.selected.as_deref(), Some("M1_0-000"));
}

/// The test case 0005 of petab-select: forward by the AIC over a space whose subspaces name the
/// problem of the test case 0001. petab-select 0.4 does not read the `initial_models.tsv` of
/// the case, so its expected model is the one of a forward search from the virtual initial
/// model; its initial model `I1_6` given as a start model is fitted first.
#[test]
fn the_test_case_0005_and_a_start_model_outside_the_space() {
    let executor = Executor::new(sigma()).unwrap();
    let text = read("model_space.tsv").replace("problem.yaml", "../0001/petab/petab_problem.yaml");
    let space = space_of_text(&text);
    // a name of no problem the host maps is the problem of the selection
    let answer = executor
        .select(&request(space.clone(), Method::Forward, Criterion::Aic), 4)
        .unwrap();
    let best = selected(&answer);
    assert_eq!(best.id, "M1_3-000");
    assert_eq!(best.step, 2);
    assert_eq!(best.predecessor.as_deref(), Some("M1_0-000"));
    assert_eq!(best.problem, None);
    close(best.objective, -4.352_662_995_589_992, "NLLH");
    close(best.criteria.aic, -4.705_325_991_179_984_5, "AIC");
    // the initial model of the case, of a subspace which is not in the space, as YAML
    let start = StartModel::from_yaml(
        "model_id: I1_6-000\nmodel_subspace_id: I1_6\nparameters: {k1: estimate, k2: estimate, \
         k3: 0}\n",
    )
    .unwrap();
    let mut request = request(space, Method::Forward, Criterion::Aic);
    request.start = Some(Start::Model(start));
    let answer = executor.select(&request, 4).unwrap();
    let steps: Vec<Vec<&str>> = answer
        .steps
        .iter()
        .map(|step| step.candidates.iter().map(String::as_str).collect())
        .collect();
    // fitted first, then the model of the space which estimates k1, k2 and k3
    assert_eq!(steps, [vec!["I1_6-000"], vec!["M1_7-000"]]);
    assert_eq!(answer.candidates[0].subspace, "I1_6");
    assert_eq!(answer.candidates[0].estimated, ["k1", "k2", "sigma_x2"]);
    assert_eq!(answer.steps[1].predecessor.as_deref(), Some("I1_6-000"));
    assert_eq!(answer.stop, Stop::NoImprovement);
    assert_eq!(answer.selected.as_deref(), Some("I1_6-000"));
}

#[test]
fn a_start_model_of_a_criterion_is_not_fitted() {
    let executor = Executor::new(sigma()).unwrap();
    // the model M1_3 of the space with its criterion: the forward search steps from it
    let start: StartModel = serde_json::from_value(serde_json::json!({
        "model_subspace_id": "M1_3",
        "parameters": {"k1": "estimate", "k2": 0.1, "k3": 0},
        "criteria": {"AIC": -4.705_325_991_163_438},
        "estimated_parameters": {"k1": 0.2},
    }))
    .unwrap();
    let mut request = request(space_of_rows(), Method::Forward, Criterion::Aic);
    request.start = Some(start.into());
    let answer = executor.select(&request, 4).unwrap();
    assert_eq!(answer.steps.len(), 1);
    assert_eq!(answer.steps[0].predecessor.as_deref(), Some("M1_3-000"));
    assert_eq!(answer.steps[0].candidates, ["M1_5-000", "M1_6-000"]);
    assert_eq!(answer.selected.as_deref(), Some("M1_3-000"));
    assert!(answer.selected_candidate().is_none());
    // NLLH: inf, as petab-select writes the predecessor of the case 0009: every step improves
    let start = StartModel::from_yaml(
        "model_subspace_id: M1_0\nparameters: {k1: 0, k2: 0, k3: 0}\ncriteria: {NLLH: inf}\n",
    )
    .unwrap();
    assert_eq!(start.criteria, [("NLLH".to_string(), f64::INFINITY)]);
    request.start = Some(start.into());
    let answer = executor.select(&request, 4).unwrap();
    assert_eq!(answer.steps[0].predecessor.as_deref(), Some("M1_0-000"));
    assert_eq!(
        answer.steps[0].candidates,
        ["M1_1-000", "M1_2-000", "M1_3-000"]
    );
    assert_eq!(selected(&answer).id, "M1_3-000");
    // a start model of a parameter the table has not is refused
    request.start = Some(Start::Model(StartModel {
        parameters: vec![("k9".to_string(), Choice::Estimate)],
        ..start_of(&request)
    }));
    let error = Selection::new(&sigma(), &request).unwrap_err().to_string();
    assert!(error.contains("k9, which is no parameter"), "{error}");
}

fn start_of(request: &SelectRequest) -> StartModel {
    match &request.start {
        Some(Start::Model(model)) => model.clone(),
        _ => panic!("a start model"),
    }
}

#[test]
fn a_lateral_search_swaps_estimated_parameters() {
    let executor = Executor::new(sigma()).unwrap();
    let mut request = request(space_of_rows(), Method::Lateral, Criterion::Aic);
    assert!(
        Selection::new(&sigma(), &request)
            .unwrap_err()
            .to_string()
            .contains("lateral search steps from a start model")
    );
    request.start = Some("M1_3-000".into());
    let answer = executor.select(&request, 4).unwrap();
    // from k1 to k2 or k3, one swap; M1_3 is best
    assert_eq!(answer.steps[1].method, Some(Move::Lateral));
    assert_eq!(answer.steps[1].candidates, ["M1_1-000", "M1_2-000"]);
    assert_eq!(answer.stop, Stop::NoImprovement);
    assert_eq!(answer.selected.as_deref(), Some("M1_3-000"));
}

/// FAMoS on the problem of the test cases 0001 to 0008: from the model which estimates every
/// parameter of the subspace, forward steps have no candidate and the method switches to
/// backward by the scheme of Gabel et al., which steps down while it improves, then forward and
/// lateral again, and the end.
#[test]
fn famos_switches_its_method_by_the_scheme() {
    let executor = Executor::new(sigma()).unwrap();
    let mut request = request(
        space("model_space_subspace.tsv"),
        Method::Famos,
        Criterion::Aic,
    );
    request.start = Some("M1-221".into());
    request.famos = Some(Famos {
        swap_parameter_sets: vec![vec!["k1".into(), "k2".into(), "k3".into()]],
        consecutive_laterals: true,
        ..Famos::default()
    });
    let answer = executor.select(&request, 4).unwrap();
    let methods: Vec<Move> = answer.steps.iter().filter_map(|step| step.method).collect();
    assert_eq!(
        methods[..3],
        [Move::Forward, Move::Backward, Move::Backward]
    );
    assert_eq!(answer.steps[1].predecessor.as_deref(), Some("M1-221"));
    assert!(answer.steps[1].accepted);
    // the best model of all is selected
    let best = selected(&answer);
    let lowest = answer
        .candidates
        .iter()
        .map(|candidate| candidate.criteria.aic)
        .fold(f64::INFINITY, f64::min);
    assert_eq!(best.criteria.aic, lowest);
    assert!(matches!(
        answer.stop,
        Stop::NoImprovement | Stop::NoCandidates
    ));
    // no model is fitted twice
    let mut ids: Vec<&str> = answer.candidates.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), answer.candidates.len());
    // the same on any number of threads, and ask/tell to the bit
    let mut one = executor.select(&request, 1).unwrap();
    let mut again = answer.clone();
    one.seconds = 0.0;
    again.seconds = 0.0;
    let json = serde_json::to_string(&again).unwrap();
    assert_eq!(serde_json::to_string(&one).unwrap(), json);
    assert_eq!(
        serde_json::to_string(&asked(&sigma(), &request)).unwrap(),
        json
    );
    // without consecutive laterals, from the virtual initial model: a successful lateral step
    // switches to forward, and a search whose every method has no candidate ends
    let mut request = crate::request(space_of_rows(), Method::Famos, Criterion::Aic);
    request.famos = Some(Famos {
        swap_parameter_sets: vec![vec!["k1".into(), "k2".into(), "k3".into()]],
        ..Famos::default()
    });
    let answer = executor.select(&request, 4).unwrap();
    assert_eq!(answer.steps[0].candidates, ["M1_0-000"]);
    assert_eq!(selected(&answer).id, "M1_3-000");
    assert_eq!(answer.stop, Stop::NoCandidates);
}

#[test]
fn the_settings_of_famos_are_checked() {
    let plan = sigma();
    let refused = |request: &SelectRequest| Selection::new(&plan, request).unwrap_err().to_string();
    let mut famos = request(space_of_rows(), Method::Famos, Criterion::Aic);
    assert!(refused(&famos).contains("swap_parameter_sets"));
    let mut forward = request(space_of_rows(), Method::Forward, Criterion::Aic);
    forward.famos = Some(Famos::default());
    assert!(refused(&forward).contains("method famos alone"));
    famos.famos = Some(Famos {
        swap_parameter_sets: vec![vec!["k1".into(), "k2".into()]],
        critical_parameter_sets: vec![vec!["k1".into()]],
        ..Famos::default()
    });
    assert!(refused(&famos).contains("critical parameter sets starts at a start model"));
    famos.start = Some("M1_2-000".into());
    assert!(refused(&famos).contains("estimates none of the critical parameters k1"));
    famos.start = Some("M1_3-000".into());
    assert!(Selection::new(&plan, &famos).is_ok());
    let scheme: serde_json::Value = serde_json::json!({
        "space": read("model_space.tsv"), "method": "famos",
        "famos": {"swap_parameter_sets": [["k1", "k2"]], "consecutive_laterals": true,
                  "method_scheme": [{"previous_methods": null, "next_method": "brute_force"}]},
    });
    let request: SelectRequest = serde_json::from_value(scheme).unwrap();
    assert!(refused(&request).contains("not brute_force"));
}

/// The test case 0009 of petab-select: FAMoS from its predecessor model (`NLLH: inf`) by the
/// AICc, lateral steps within one swap set of the 32 parameters, consecutive laterals. The
/// steps are the ones of the `expected_summary.tsv` of the case: one forward step which
/// improves and one which does not, ten backward steps, nine of which improve, a forward and a
/// lateral step which do not, and the end; the model selected is the expected one.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "fits 339 candidates: run it with --release, as the tests of python do"
)]
fn famos_selects_the_model_of_the_test_case_0009() {
    let executor = Executor::new(plan_of("famos/problem.yaml")).unwrap();
    let space = space_of_text(&read("famos/model_space.tsv"));
    let swap = space.parameters();
    let mut request = request(space, Method::Famos, Criterion::Aicc);
    request.start = Some(
        StartModel::from_yaml(&read("famos/predecessor_model.yaml"))
            .unwrap()
            .into(),
    );
    request.famos = Some(Famos {
        swap_parameter_sets: vec![swap],
        consecutive_laterals: true,
        ..Famos::default()
    });
    request.fit.starts = 2;
    request.fit.optimizer.max_iterations = 1000;
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);
    let answer = executor.select(&request, threads).unwrap();
    let steps: Vec<(Move, usize)> = answer
        .steps
        .iter()
        .map(|step| (step.method.unwrap(), step.candidates.len()))
        .collect();
    let mut expected = vec![(Move::Forward, 17), (Move::Forward, 16)];
    expected.extend((7..=16).rev().map(|n| (Move::Backward, n)));
    expected.extend([(Move::Forward, 23), (Move::Lateral, 168)]);
    assert_eq!(steps, expected);
    // the criterion of the current model after every step which improved, as the summary
    let current = [
        -1_688.480_660_464_024_6,
        -1_690.781_203_003_466_3,
        -1_693.062_189_745_012_3,
        -1_695.323_741_885_311,
        -1_697.562_386_908_681_4,
        -1_699.774_480_186_559_7,
        -1_701.947_756_814_406_1,
        -1_704.098_938_109_405_7,
        -1_706.240_107_896_267,
        -1_708.110_992_470_788,
    ];
    let improved: Vec<f64> = answer
        .steps
        .iter()
        .filter(|step| step.accepted)
        .map(|step| {
            let best = step.best.as_ref().unwrap();
            answer
                .candidates
                .iter()
                .find(|c| c.id == *best)
                .unwrap()
                .criteria
                .aicc
        })
        .collect();
    assert_eq!(improved.len(), current.len());
    // to the noise of the fits: the step to -1697.56 finds a slightly better optimum here
    for (value, expected) in improved.iter().zip(current) {
        assert!((value - expected).abs() < 1e-2, "{value} and {expected}");
    }
    assert_eq!(answer.stop, Stop::NoImprovement);
    // the expected model of the case: its criteria and its parameters
    let best = selected(&answer);
    assert_eq!(best.id, "M-01000100001000010010000000010001");
    assert_eq!(best.n_estimated, 8);
    assert_eq!(best.n_measurements, 252);
    close(best.objective, -862.351_792_531_398_1, "NLLH");
    close(best.criteria.aicc, -1_708.110_992_470_203_7, "AICc");
    let expected = [
        ("a_0ac_k08", 0.408_503_552_732_912_67),
        ("a_k05_k05k12", 30.888_150_959_586_138),
        ("a_k12_k05k12", 8.267_845_459_216_893),
        ("a_k16_k12k16", 10.424_629_099_941_777),
        ("a_k05k12_k05k08k12", 4.872_747_603_868_694),
        ("a_k12k16_k08k12k16", 33.037_691_743_876_33),
        ("a_k08k12k16_4ac", 53.801_064_715_934_21),
        ("a_b", 0.066_758_195_712_871_03),
    ];
    for (id, value) in expected {
        let at = best.estimated.iter().position(|known| known == id).unwrap();
        assert!(
            (best.x[at] / value - 1.0).abs() < 1e-3,
            "{id}: {} and {value}",
            best.x[at]
        );
    }
}

/// A model space whose subspaces select in two problems: the candidates of each are plans of
/// their problem, compared by their criteria of their own `k` and `n`.
#[test]
fn the_subspaces_of_a_space_select_in_their_problems() {
    let main = Executor::new(sigma()).unwrap();
    let other = Executor::new(unit_noise()).unwrap();
    let unit = read("model_space_unit_noise.tsv").replace("M1_", "U1_");
    let text = format!(
        "{}{}",
        read("model_space.tsv"),
        unit.lines().skip(1).collect::<Vec<_>>().join("\n")
    );
    let request = request(space_of_text(&text), Method::BruteForce, Criterion::Bic);
    let others = [("problem_unit_noise.yaml".to_string(), &other)];
    let answer = main.select_with(&request, &others, 4).unwrap();
    assert_eq!(answer.candidates.len(), 16);
    let of = |id: &str| answer.candidates.iter().find(|c| c.id == id).unwrap();
    assert_eq!(of("M1_3-000").problem, None);
    assert_eq!(
        of("U1_0-000").problem.as_deref(),
        Some("problem_unit_noise.yaml")
    );
    // the noise is estimated in one problem and 1 in the other
    assert_eq!(of("M1_0-000").estimated, ["sigma_x2"]);
    assert_eq!(of("U1_0-000").n_estimated, 0);
    // a candidate of the other problem has the criteria of a selection in it alone
    let alone = other
        .select(
            &crate::request(
                space("model_space_unit_noise.tsv"),
                Method::BruteForce,
                Criterion::Bic,
            ),
            4,
        )
        .unwrap();
    for candidate in &alone.candidates {
        let id = candidate.id.replace("M1_", "U1_");
        close(of(&id).criteria.bic, candidate.criteria.bic, &id);
    }
    // the sigma of the one problem fits the data better than the noise 1 of the other
    assert_eq!(answer.selected.as_deref(), Some("M1_3-000"));
    assert!(
        answer
            .ranking
            .iter()
            .position(|row| row.id.starts_with("U1_"))
            .unwrap()
            > 0
    );
    // the same on any number of threads and ask/tell to the bit
    let mut one = main.select_with(&request, &others, 1).unwrap();
    let mut again = answer.clone();
    one.seconds = 0.0;
    again.seconds = 0.0;
    let json = serde_json::to_string(&again).unwrap();
    assert_eq!(serde_json::to_string(&one).unwrap(), json);
    let plans = [("problem_unit_noise.yaml".to_string(), unit_noise())];
    assert_eq!(
        serde_json::to_string(&asked_with(&sigma(), &plans, &request)).unwrap(),
        json
    );
}

/// The problem of the noise sigma_x2 an inner parameter (`parameterType` sigma).
fn hierarchical() -> Plan {
    plan_of("problem_hierarchical.yaml")
}

/// Hierarchical fits of the candidates of the test case 0002: the noise solved in closed form,
/// counted in `k`, the model and the criteria of the fits of every parameter.
#[test]
fn hierarchical_fits_select_the_model_of_the_fits_of_every_parameter() {
    let executor = Executor::new(hierarchical()).unwrap();
    let mut request = request(space_of_rows(), Method::Forward, Criterion::Aic);
    request.hierarchical = true;
    let answer = executor.select(&request, 4).unwrap();
    assert!(answer.hierarchical);
    let best = selected(&answer);
    assert_eq!(best.id, "M1_3-000");
    assert_eq!(best.estimated, ["k1", "sigma_x2"]);
    assert_eq!(best.inner_parameters, ["sigma_x2"]);
    assert_eq!(best.n_estimated, 2);
    close(best.objective, -4.352_662_995_581_719, "NLLH");
    close(best.criteria.aic, -4.705_325_991_163_438, "AIC");
    // a candidate whose only estimated parameter is the noise: the inner problem alone
    let first = &answer.candidates[0];
    assert_eq!(first.id, "M1_0-000");
    assert_eq!(first.estimated, ["sigma_x2"]);
    assert!(first.error.is_none(), "{:?}", first.error);
    // the same on any number of threads and ask/tell to the bit
    let mut one = executor.select(&request, 1).unwrap();
    let mut again = answer.clone();
    one.seconds = 0.0;
    again.seconds = 0.0;
    let json = serde_json::to_string(&again).unwrap();
    assert_eq!(serde_json::to_string(&one).unwrap(), json);
    assert_eq!(
        serde_json::to_string(&asked(&hierarchical(), &request)).unwrap(),
        json
    );
    // a space which names the inner parameter, and a problem which marks none, are refused
    let mut named = request.clone();
    named.space = space_of_text("model_subspace_id\tk1\tsigma_x2\nM\testimate\t0.1;estimate\n");
    let error = Selection::new(&hierarchical(), &named)
        .unwrap_err()
        .to_string();
    assert!(error.contains("names the sigma sigma_x2"), "{error}");
    let error = Selection::new(&sigma(), &request).unwrap_err().to_string();
    assert!(error.contains("marks no estimated parameter"), "{error}");
}

#[test]
fn the_new_fields_read_back_from_a_store_of_results_to_the_bit() {
    use sbmlsim_petab::results::{Identity, Results, SELECT};
    let plan = hierarchical();
    let executor = Executor::new(plan.clone()).unwrap();
    let mut request = request(space_of_rows(), Method::Famos, Criterion::Aic);
    request.hierarchical = true;
    request.famos = Some(Famos {
        swap_parameter_sets: vec![vec!["k1".into(), "k2".into(), "k3".into()]],
        consecutive_laterals: true,
        ..Famos::default()
    });
    let answer = executor.select(&request, 2).unwrap();
    assert!(answer.steps.iter().all(|step| step.method.is_some()));
    let mut store = Results::new(Identity::of(&plan));
    store.push(SELECT, None, &answer).unwrap();
    let read = Results::from_json(&store.to_json()).unwrap();
    let again: SelectAnswer = read.get(SELECT, None).unwrap().unwrap();
    assert_eq!(format!("{again:?}"), format!("{answer:?}"));
    // an answer of 0.82 without them reads with their defaults
    let old: SelectAnswer = serde_json::from_value(serde_json::json!({
        "contract": "select/1", "method": "forward", "criterion": "AIC", "threshold": 0.0,
        "candidates": [{"id": "M-0", "subspace": "M", "step": 1, "predecessor": null,
            "parameters": {"k1": "estimate"}, "estimated": ["k1"], "x": [0.2],
            "objective": 1.0, "n_estimated": 1, "n_measurements": 6, "n_priors": 0,
            "criteria": {"AIC": 4.0, "AICc": 4.0, "BIC": 4.0}, "runs": [], "error": null}],
        "steps": [{"step": 1, "predecessor": null, "candidates": ["M-0"], "best": "M-0",
            "accepted": true}],
        "ranking": [], "selected": "M-0", "stop": "no_candidates",
        "fit": {"starts": 1, "seed": 0, "sampling": "uniform", "optimizer": {}}, "seconds": 0.0,
    }))
    .unwrap();
    assert!(!old.hierarchical && old.steps[0].method.is_none());
    assert!(old.candidates[0].problem.is_none() && old.candidates[0].inner_parameters.is_empty());
}
