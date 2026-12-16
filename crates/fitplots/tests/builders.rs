//! What every builder draws: its axes, its elements and the values they carry, and the inputs
//! at the edges (failed starts, a single start, empty groups, nothing to draw).

// the tests compare with tolerances, which the functions of the standard library meet
#![allow(clippy::disallowed_methods)]

use serde_json::{Value, json};

/// The spec of a plot of an input, as JSON; it renders.
fn spec(plot: &str, input: Value) -> Value {
    let text =
        sbmlsim_fitplots::build(plot, &input.to_string()).unwrap_or_else(|e| panic!("{plot}: {e}"));
    let figure = sbmlsim_plot::parse(&text).unwrap_or_else(|e| panic!("{plot}: {e}"));
    let svg = sbmlsim_plot::render_svg(&figure);
    assert!(
        svg.starts_with("<svg") && !svg.contains("NaN"),
        "{plot}: {svg}"
    );
    serde_json::from_str(&text).unwrap()
}

/// The elements of the plot `k`.
fn elements(spec: &Value, k: usize) -> &Vec<Value> {
    spec["plots"][k]["elements"].as_array().expect("elements")
}

/// The element of a legend group (or id) in the plot `k`.
fn of_group<'a>(spec: &'a Value, k: usize, group: &str) -> Vec<&'a Value> {
    elements(spec, k)
        .iter()
        .filter(|e| e["legend"] == group || e["id"] == group)
        .collect()
}

/// The numbers of a column, a gap NaN.
fn numbers(column: &Value) -> Vec<f64> {
    column
        .as_array()
        .expect("a column")
        .iter()
        .map(|v| v.as_f64().unwrap_or(f64::NAN))
        .collect()
}

fn texts(spec: &Value, k: usize) -> Vec<String> {
    elements(spec, k)
        .iter()
        .filter(|e| e["kind"] == "text")
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect()
}

fn runs() -> Value {
    json!([
        {"objective": 12.0, "cost": 12.0, "status": "SolverConverged", "iterations": 8,
         "x": [0.1, 2.0], "trace": [40.0, 20.0, 12.5, 12.0]},
        {"objective": 10.0, "cost": 10.0, "status": "RelativeCostTolerance", "iterations": 5,
         "x": [0.2, 1.0], "trace": [{"cost": 30.0}, {"cost": 11.0}, {"cost": 10.0}]},
        {"objective": 15.0, "cost": 15.0, "status": "MaxIterations", "iterations": 100,
         "x": [0.3, 3.0], "trace": [50.0, 15.0]},
        {"objective": null, "cost": null, "status": "Failed", "iterations": 0, "x": [0.4, 4.0]}
    ])
}

#[test]
fn waterfall_sorts_the_starts_relative_to_the_best_on_a_log_axis() {
    let s = spec("waterfall", json!({"runs": runs()}));
    let plot = &s["plots"][0];
    assert_eq!(plot["y"]["scale"], "log");
    let line = &of_group(&s, 0, "objectives")[0];
    assert_eq!(numbers(&line["x"]), vec![1.0, 2.0, 3.0]);
    assert_eq!(numbers(&line["y"]), vec![1.0, 3.0, 6.0]);
    let converged = &of_group(&s, 0, "converged")[0];
    assert_eq!(converged["label"], "converged (2)");
    assert_eq!(numbers(&converged["x"]), vec![1.0, 2.0]);
    let stopped = &of_group(&s, 0, "stopped")[0];
    assert_eq!(stopped["label"], "not converged (1)");
    assert_eq!(numbers(&stopped["x"]), vec![3.0]);
    // a failed start has no objective: a cross near the top of the axis, after the others
    let failed = &of_group(&s, 0, "failed")[0];
    assert_eq!(failed["label"], "failed (1)");
    assert_eq!(numbers(&failed["x"]), vec![4.0]);
    let top = plot["y"]["max"].as_f64().unwrap();
    let y = numbers(&failed["y"])[0];
    assert!(y > 6.0 && y < top, "{y} within (6, {top})");
}

#[test]
fn waterfall_of_a_single_start_and_of_failed_starts_only() {
    let one = spec(
        "waterfall",
        json!({"runs": [{"objective": -3.5, "status": "SolverConverged"}]}),
    );
    assert_eq!(numbers(&of_group(&one, 0, "converged")[0]["y"]), vec![1.0]);
    let failed = spec(
        "waterfall",
        json!({"runs": [{"objective": null}, {"objective": "inf", "status": "Failed"}]}),
    );
    assert_eq!(of_group(&failed, 0, "failed")[0]["label"], "failed (2)");
    assert!(
        texts(&failed, 0).iter().any(|t| t.contains("no start")),
        "{failed}"
    );
    let none = spec("waterfall", json!({"runs": []}));
    assert!(texts(&none, 0).iter().any(|t| t.contains("no start")));
}

#[test]
fn traces_draw_the_objective_where_the_runs_give_their_offset() {
    // the runs of PetabProblem.fit: the cost of the optimizer, the objective of the page
    let mut runs = runs();
    for run in runs.as_array_mut().unwrap() {
        run["offset"] = json!(5.0);
    }
    let s = spec("traces", json!({ "runs": runs }));
    assert_eq!(s["plots"][0]["y"]["label"], "Objective");
    let trace = &of_group(&s, 0, "trace_1")[0];
    assert_eq!(numbers(&trace["y"]), vec![25.0, 6.0, 5.0]);
    let end = &of_group(&s, 0, "end_2")[0];
    assert_eq!(numbers(&end["y"]), vec![10.0]);
    // a run without its offset: the costs of every run, as before
    let mut mixed = runs.clone();
    mixed[0]["offset"] = json!(null);
    let s = spec("traces", json!({ "runs": mixed }));
    assert_eq!(s["plots"][0]["y"]["label"], "Cost");
    assert_eq!(
        numbers(&of_group(&s, 0, "trace_1")[0]["y"]),
        vec![30.0, 11.0, 10.0]
    );
}

#[test]
fn traces_draw_the_cost_of_every_iteration_and_the_final_cost() {
    let s = spec("traces", json!({"runs": runs()}));
    assert_eq!(s["plots"][0]["y"]["scale"], "log");
    let curves: Vec<_> = elements(&s, 0)
        .iter()
        .filter(|e| e["id"].as_str().unwrap().starts_with("trace_"))
        .collect();
    assert_eq!(curves.len(), 3, "a curve per start with a trace");
    assert_eq!(numbers(&curves[0]["x"]), vec![0.0, 1.0, 2.0, 3.0]);
    assert_eq!(numbers(&curves[1]["y"]), vec![30.0, 11.0, 10.0]);
    let ends: Vec<_> = elements(&s, 0)
        .iter()
        .filter(|e| e["id"].as_str().unwrap().starts_with("end_"))
        .collect();
    assert_eq!(ends.len(), 3);
    assert_eq!(ends[2]["style"]["color"], "#000000");
    assert_eq!(numbers(&ends[2]["y"]), vec![15.0]);
}

#[test]
fn traces_without_any_trace_say_so() {
    let s = spec("traces", json!({"runs": [{"objective": 1.0}]}));
    assert!(texts(&s, 0).iter().any(|t| t.contains("no trace")));
    // a cost of zero has no logarithm: the axis stays linear
    let zero = spec(
        "traces",
        json!({"runs": [{"objective": 0.0, "trace": [1.0, 0.0]}]}),
    );
    assert_eq!(zero["plots"][0]["y"]["scale"], "linear");
}

fn evaluation() -> Value {
    json!({
        "measurements": [
            {"observableId": "A", "experimentId": "e1", "time": 0, "measurement": 1.0},
            {"observableId": "A", "experimentId": "e1", "time": "1", "measurement": 2.0},
            {"observableId": "A", "experimentId": "e2", "time": 2, "measurement": 4.0},
            {"observableId": "B", "experimentId": "e1", "time": 0, "measurement": 10.0},
            {"observableId": "B", "experimentId": "e2", "time": 1, "measurement": 20.0},
            {"observableId": "B", "experimentId": "e2", "time": 2, "measurement": 40.0}
        ],
        "simulated": [1.1, 1.9, 4.4, 9.0, 22.0, 38.0],
        "sigma": [0.1, 0.1, 0.2, 1.0, 2.0, 2.0]
    })
}

#[test]
fn goodness_of_fit_has_a_square_log_panel_per_observable_with_the_identity() {
    let s = spec("goodness_of_fit", evaluation());
    assert_eq!(s["plots"].as_array().unwrap().len(), 2);
    let a = &s["plots"][0];
    assert_eq!(a["title"], "A");
    assert_eq!(a["x"]["scale"], "log");
    assert_eq!(a["x"]["min"], a["y"]["min"]);
    assert_eq!(a["x"]["max"], a["y"]["max"]);
    let identity = &of_group(&s, 0, "line:identity")[0];
    assert_eq!(identity["style"]["color"], "#000000");
    assert_eq!(numbers(&identity["x"]), numbers(&identity["y"]));
    assert_eq!(of_group(&s, 0, "line:twofold").len(), 2);
    let e1 = &of_group(&s, 0, "e1")[0];
    assert_eq!(numbers(&e1["x"]), vec![1.0, 2.0]);
    assert_eq!(numbers(&e1["y"]), vec![1.1, 1.9]);
    // the experiments, the identity and twofold in one legend right of the panels
    let groups = &s["legends"][0]["groups"];
    assert_eq!(
        groups,
        &json!([
            "e1",
            "e2",
            "line:identity",
            "line:twofold",
            "noise:interval"
        ])
    );
}

/// The lines of twofold of the panel `k`: `f = 2y` and `f = y/2`, and the identity, from
/// beyond the limits of the panel on either side, which an equal aspect may widen.
fn assert_twofold(s: &Value, k: usize) {
    let lines = of_group(s, k, "line:twofold");
    assert_eq!(lines.len(), 2, "panel {k}: {lines:?}");
    let (lo, hi) = (
        s["plots"][k]["x"]["min"].as_f64().unwrap(),
        s["plots"][k]["x"]["max"].as_f64().unwrap(),
    );
    let identity = of_group(s, k, "line:identity")[0];
    for (line, factor) in lines.iter().zip([2.0, 0.5]).chain([(&identity, 1.0)]) {
        let (x, y) = (numbers(&line["x"]), numbers(&line["y"]));
        assert_eq!(x.len(), 2);
        assert!(x[0] < lo && x[1] > hi, "panel {k}: {x:?} within {lo}..{hi}");
        for (x, y) in x.iter().zip(&y) {
            assert!(
                (y - factor * x).abs() <= 1e-12 * x.abs().max(1.0),
                "{x} {y}"
            );
        }
    }
    for line in &lines {
        assert_eq!(line["label"], "2-fold");
    }
}

#[test]
fn goodness_of_fit_of_values_which_are_not_positive_is_linear_with_twofold() {
    let mut e = evaluation();
    e["measurements"][0]["measurement"] = json!(-1.0);
    let s = spec("goodness_of_fit", e);
    assert_eq!(s["plots"][0]["x"]["scale"], "linear");
    assert_twofold(&s, 0);
    assert_eq!(s["plots"][1]["x"]["scale"], "log");
    assert_twofold(&s, 1);
}

#[test]
fn goodness_of_fit_labels_the_axes_of_every_panel_with_their_scale_and_an_equal_aspect() {
    let mut e = evaluation();
    e["simulated"][0] = json!(0.0);
    e["measurements"].as_array_mut().unwrap().extend([
        json!({"observableId": "C", "time": 0, "measurement": 3.0}),
        json!({"observableId": "D", "time": 0, "measurement": 5.0}),
    ]);
    e["simulated"]
        .as_array_mut()
        .unwrap()
        .extend([json!(3.3), json!(4.5)]);
    e["sigma"]
        .as_array_mut()
        .unwrap()
        .extend([json!(0.1), json!(0.1)]);
    let s = spec("goodness_of_fit", e);
    // two rows of panels whose limits are their own: every panel labels both axes
    assert_eq!(s["grid"]["rows"], 2);
    for k in 0..4 {
        let p = &s["plots"][k];
        assert_ne!(p["x"]["label_visible"], false, "panel {k}");
        assert_ne!(p["y"]["label_visible"], false, "panel {k}");
        assert_eq!(p["aspect"], "equal", "panel {k}");
        assert_eq!(p["x"]["min"], p["y"]["min"]);
        assert_eq!(p["x"]["max"], p["y"]["max"]);
    }
    // the rows apart by more than the room of the label of a row and the title of the next
    assert_eq!(s["grid"]["hspace"], 0.42);
    // the scale of a panel is in the labels of its axes
    assert_eq!(s["plots"][0]["x"]["label"], "Measurement y");
    assert_eq!(s["plots"][0]["y"]["label"], "Prediction f(x)");
    assert_eq!(s["plots"][1]["x"]["label"], "Measurement y (log)");
    assert_eq!(s["plots"][1]["y"]["label"], "Prediction f(x) (log)");
}

#[test]
fn goodness_of_fit_of_a_prediction_of_zero_has_the_lines_of_twofold() {
    // an observable which starts at zero, as pSTAT5A_rel of Boehm: its prediction at time zero
    // is 0, so its panel is linear, and it still has the lines of twofold, as every panel
    let mut e = evaluation();
    e["simulated"][0] = json!(0.0);
    let s = spec("goodness_of_fit", e);
    assert_eq!(s["plots"][0]["x"]["scale"], "linear");
    assert!(s["plots"][0]["x"]["min"].as_f64().unwrap() < 0.0);
    assert_twofold(&s, 0);
    assert_twofold(&s, 1);
    let groups = &s["legends"][0]["groups"];
    assert_eq!(
        groups,
        &json!([
            "e1",
            "e2",
            "line:identity",
            "line:twofold",
            "noise:interval"
        ])
    );
}

#[test]
fn goodness_of_fit_by_experiment_has_a_panel_per_experiment() {
    let mut e = evaluation();
    e["by"] = json!("experiment");
    let s = spec("goodness_of_fit", e);
    let titles: Vec<_> = s["plots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["title"].clone())
        .collect();
    assert_eq!(titles, vec![json!("e1"), json!("e2")]);
}

#[test]
fn bland_altman_draws_the_log_ratio_with_its_agreement() {
    let s = spec("bland_altman", evaluation());
    let a = &s["plots"][0];
    assert_eq!(a["x"]["scale"], "log");
    assert_eq!(a["y"]["label"], "log10(f(x) / y)");
    let e1 = &of_group(&s, 0, "e1")[0];
    let y = numbers(&e1["y"]);
    assert!((y[0] - (1.1f64 / 1.0).log10()).abs() < 1e-12);
    let x = numbers(&e1["x"]);
    assert!((x[1] - (2.0f64 * 1.9).sqrt()).abs() < 1e-12);
    assert_eq!(of_group(&s, 0, "line:bias").len(), 1);
    assert_eq!(of_group(&s, 0, "line:limits").len(), 2);
    assert!(texts(&s, 0).iter().any(|t| t.contains("bias")));
}

#[test]
fn bland_altman_of_values_which_are_not_positive_is_the_difference() {
    let mut e = evaluation();
    e["measurements"][3]["measurement"] = json!(0.0);
    let s = spec("bland_altman", e);
    let b = &s["plots"][1];
    assert_eq!(b["x"]["scale"], "linear");
    assert_eq!(b["y"]["label"], "Difference f(x) - y");
}

#[test]
fn residual_boxplot_has_a_box_per_observable_and_marks_an_empty_one() {
    let mut e = evaluation();
    e["measurements"]
        .as_array_mut()
        .unwrap()
        .push(json!({"observableId": "C", "experimentId": "e1", "time": 0, "measurement": 1.0}));
    e["simulated"].as_array_mut().unwrap().push(Value::Null);
    e["sigma"].as_array_mut().unwrap().push(json!(1.0));
    let s = spec("residual_boxplot", e);
    let plot = &s["plots"][0];
    assert_eq!(plot["x"]["categories"], json!(["A", "B", "C"]));
    let boxes: Vec<_> = elements(&s, 0)
        .iter()
        .filter(|e| e["kind"] == "box")
        .collect();
    assert_eq!(boxes.len(), 2, "no box of C, whose residual is no number");
    // the weighted residual (y - f(x)) / sigma
    let median = boxes[0]["stats"][0]["median"].as_f64().unwrap();
    assert!((median - (-1.0)).abs() < 1e-9, "{median}");
    assert!(texts(&s, 0).contains(&"n/a".to_owned()));
}

#[test]
fn cost_bar_sums_the_squared_weighted_residuals_per_group() {
    let s = spec("cost_bar", evaluation());
    let bars: Vec<_> = elements(&s, 0)
        .iter()
        .filter(|e| e["kind"] == "bar")
        .collect();
    let heights = numbers(&bars[0]["height"]);
    let a = 1.0 + 1.0 + 4.0;
    let b = 1.0 + 1.0 + 1.0;
    assert!(
        (heights[0] - a).abs() < 1e-9 && (heights[1] - b).abs() < 1e-9,
        "{heights:?}"
    );
    assert_eq!(bars[0]["horizontal"], true);
    let counts = elements(&s, 1).iter().find(|e| e["kind"] == "bar").unwrap();
    assert_eq!(numbers(&counts["height"]), vec![3.0, 3.0]);
}

#[test]
fn an_evaluation_of_wrong_lengths_is_refused() {
    let mut e = evaluation();
    e["simulated"].as_array_mut().unwrap().pop();
    let error = sbmlsim_fitplots::build("goodness_of_fit", &e.to_string()).unwrap_err();
    assert!(
        error.to_string().contains("6 measurements and 5 simulated"),
        "{error}"
    );
}

#[test]
fn parameters_place_the_best_fit_within_the_bounds_on_their_scale() {
    let s = spec(
        "parameters",
        json!({"parameters": ["k1", "k2", "offset"], "lower": [1e-3, 0.1, -5.0],
               "upper": [1e3, 10.0, 5.0], "nominal": [1.0, 1.0, 0.0], "x": [1e2, 9.95, 2.5],
               "scales": ["log10", "lin", "lin"],
               "runs": [{"objective": 1.0, "status": "SolverConverged", "x": [10.0, 5.0, 0.0]},
                        {"objective": 2.0, "status": "PopulationConverged", "x": [1.0, 2.0, 1.0]},
                        {"objective": null, "status": "Failed", "x": [1.0, 2.0, 1.0]}]}),
    );
    let plot = &s["plots"][0];
    assert_eq!(
        plot["y"]["categories"],
        json!(["k1 (log10)", "k2", "offset"])
    );
    let best = &of_group(&s, 0, "best")[0];
    let x = numbers(&best["x"]);
    assert!(
        (x[0] - 5.0 / 6.0).abs() < 1e-12,
        "log10 of 1e2 within [1e-3, 1e3]: {x:?}"
    );
    assert!((x[2] - 0.75).abs() < 1e-12);
    let nominal = &of_group(&s, 0, "nominal")[0];
    assert!((numbers(&nominal["x"])[0] - 0.5).abs() < 1e-12);
    // within 1 % of a bound is marked
    let at_bound = &of_group(&s, 0, "at_bound")[0];
    assert_eq!(numbers(&at_bound["y"]), vec![1.0]);
    assert!(
        texts(&s, 0).iter().any(|t| t == "100  [0.001, 1000]"),
        "{:?}",
        texts(&s, 0)
    );
    // the final points of the converged starts, not of the failed one
    let starts = &of_group(&s, 0, "starts")[0];
    assert_eq!(numbers(&starts["x"]).len(), 2 * 3);
    let error = sbmlsim_fitplots::build(
        "parameters",
        &json!({"parameters": ["a", "b"], "lower": [0, 0], "upper": [1, 1], "x": [0.5, 0.5],
                "runs": [{"objective": 1.0, "x": [0.5]}]})
        .to_string(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("run 0 has 1 values of x"),
        "{error}"
    );
}

#[test]
fn observables_draw_the_data_and_the_prediction_per_observable() {
    let s = spec("observables", evaluation());
    assert_eq!(s["plots"].as_array().unwrap().len(), 2);
    let data = &of_group(&s, 0, "data_0_0")[0];
    assert_eq!(numbers(&data["x"]), vec![0.0, 1.0]);
    assert_eq!(numbers(&data["y"]), vec![1.0, 2.0]);
    assert_eq!(numbers(&data["yerr"]), vec![0.1, 0.1]);
    let fit = &of_group(&s, 0, "fit_0_0")[0];
    assert_eq!(numbers(&fit["x"]), vec![0.0, 1.0]);
    assert_eq!(numbers(&fit["y"]), vec![1.1, 1.9]);
    assert_eq!(fit["legend"], "e1");
}

#[test]
fn observables_draw_given_curves() {
    let mut e = evaluation();
    e["curves"] = json!([{"observable": "A", "experiment": "e1", "time": [0, 0.5, 1], "values": [1.1, 1.5, 1.9]}]);
    let s = spec("observables", e);
    let fit = &of_group(&s, 0, "fit_0_0")[0];
    assert_eq!(numbers(&fit["x"]), vec![0.0, 0.5, 1.0]);
}

fn profile(parameter: &str) -> Value {
    json!({"parameter": parameter, "values": [0.5, 0.8, 1.0, 1.5, 2.0],
           "objectives": [14.0, 11.0, 10.0, 11.5, 15.0], "converged": [true, true, true, true, false],
           "value": 1.0, "objective": 10.0, "lower": 0.1, "upper": 10.0,
           "interval": [0.6, 1.7], "identifiability": "identifiable"})
}

#[test]
fn profiles_draw_a_panel_per_parameter_with_the_threshold() {
    let s = spec(
        "profiles",
        json!({"threshold": 11.92, "minimum": 10.0, "level": 0.95,
               "profiles": [profile("k1"), profile("k2")]}),
    );
    assert_eq!(s["plots"].as_array().unwrap().len(), 2);
    assert_eq!(s["plots"][0]["title"], "k1: identifiable");
    assert_eq!(s["plots"][0]["x"]["scale"], "log");
    let threshold = &of_group(&s, 0, "threshold")[0];
    assert_eq!(threshold["value"], 11.92);
    let curve = &of_group(&s, 0, "profile")[0];
    assert_eq!(numbers(&curve["x"]).len(), 4, "the converged points");
    assert_eq!(curve["style"]["color"], "#2ca02c");
    let failed = &of_group(&s, 0, "failed")[0];
    assert_eq!(numbers(&failed["y"]), vec![11.92]);
    assert!(s["title"].as_str().unwrap().contains("95%"));
}

#[test]
fn correlation_is_a_heatmap_of_minus_one_to_one() {
    let s = spec(
        "correlation",
        json!({"parameters": ["a", "b"], "matrix": [[1.0, -0.5], [-0.5, 1.0]]}),
    );
    let heat = &elements(&s, 0)[0];
    assert_eq!(heat["kind"], "heatmap");
    assert_eq!(heat["scale"]["low"], -1.0);
    assert_eq!(heat["scale"]["high"], 1.0);
    assert_eq!(heat["text"][0][1], "-0.50");
    assert_eq!(heat["cells"], "circle");
    let error = sbmlsim_fitplots::build(
        "correlation",
        &json!({"parameters": ["a"], "matrix": [[1.0, 2.0]]}).to_string(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("1 parameters"), "{error}");
}

/// The panel of the correlations is a square, which the matrix fills: no line of an axis runs
/// past it, whatever the lengths of the names of the parameters.
#[test]
fn the_panel_of_the_correlations_is_the_square_of_the_matrix() {
    for names in [
        vec!["a", "b", "c"],
        vec!["log10_Epo_degradation_BaF3", "k", "log10_sd_pSTAT5A_rel"],
    ] {
        let n = names.len();
        let matrix: Vec<Vec<f64>> = (0..n)
            .map(|i| (0..n).map(|j| if i == j { 1.0 } else { 0.2 }).collect())
            .collect();
        let text = sbmlsim_fitplots::build(
            "correlation",
            &json!({"parameters": names, "matrix": matrix}).to_string(),
        )
        .unwrap();
        let figure = sbmlsim_plot::parse(&text).unwrap();
        let rect = sbmlsim_plot::geometry(&figure).plots[0].rect;
        assert!(
            (rect.width - rect.height).abs() < 0.02,
            "{names:?}: {} by {}",
            rect.width,
            rect.height
        );
    }
}

#[test]
fn sobol_bars_prefer_bootstrap_sd_over_confidence_intervals() {
    let s = spec(
        "sensitivity",
        json!({
            "parameters": ["k"], "method": "sobol",
            "outputs": [{"name": "objective", "S1": [0.6], "ST": [0.7],
                         "S1Conf": [0.1], "STConf": [0.2], "S1Sd": [0.05], "ST_sd": [0.09]}]
        }),
    );
    assert_eq!(numbers(&of_group(&s, 0, "S1")[0]["err"]), vec![0.05]);
    assert_eq!(numbers(&of_group(&s, 0, "ST")[0]["err"]), vec![0.09]);
    assert_eq!(s["plots"][0]["x"]["label"], "Sobol index (±1 bootstrap SD)");
}

#[test]
fn sensitivity_draws_first_and_total_order_bars_per_output() {
    let s = spec(
        "sensitivity",
        json!({"parameters": ["k1", "k2"], "method": "sobol",
               "outputs": [{"name": "objective", "S1": [0.6, null], "ST": [0.7, null],
                            "S1_conf": [0.05, null], "ST_conf": [0.06, null]},
                           {"name": "A", "S1": [0.1, 0.8], "ST": [0.2, 0.9]}]}),
    );
    assert_eq!(s["plots"].as_array().unwrap().len(), 2);
    let first = &of_group(&s, 0, "S1")[0];
    assert_eq!(first["style"]["color"], "#2a78d6");
    assert_eq!(numbers(&first["x"]), vec![-0.2, 0.8]);
    assert_eq!(of_group(&s, 0, "ST")[0]["style"]["color"], "#eb6834");
    assert!(texts(&s, 0).contains(&"n/a".to_owned()));
    assert_eq!(first["horizontal"], true);
    assert_eq!(s["plots"][0]["x"]["label"], "Sobol index");
    assert_eq!(s["plots"][0]["y"]["categories"], json!(["k1", "k2"]));
    assert_eq!(s["legends"][0]["groups"], json!(["S1", "ST"]));
}

/// The values of the cells of a correlation matrix are written while a cell is at least 28
/// pixels wide, up to 32 parameters; the discs of a larger matrix stand alone.
#[test]
fn correlations_carry_their_values_up_to_32_parameters() {
    for (n, shown) in [(9, true), (32, true), (33, false), (40, false)] {
        let names: Vec<String> = (0..n).map(|k| format!("p{k}")).collect();
        let matrix: Vec<Vec<f64>> = (0..n)
            .map(|i| (0..n).map(|j| if i == j { 1.0 } else { 0.1 }).collect())
            .collect();
        let s = spec(
            "correlation",
            json!({"parameters": names, "matrix": matrix}),
        );
        let heat = &elements(&s, 0)[0];
        assert_eq!(heat.get("text").is_some(), shown, "{n} parameters");
    }
}

/// A small negative estimate of an index, or a correlation which rounds to zero, reads `0.00`.
#[test]
fn a_value_which_rounds_to_zero_has_no_sign() {
    let s = spec(
        "correlation",
        json!({"parameters": ["a", "b"], "matrix": [[1.0, -0.004], [-0.004, 1.0]]}),
    );
    assert_eq!(elements(&s, 0)[0]["text"][0][1], "0.00");
    let s = spec(
        "sensitivity_matrix",
        json!({"parameters": ["k1"], "outputs": [{"name": "A", "S1": [-0.001], "ST": [-0.012]}]}),
    );
    assert_eq!(elements(&s, 0)[0]["text"][0][0], "0.00");
    assert_eq!(elements(&s, 1)[0]["text"][0][0], "-0.01");
}

#[test]
fn sensitivity_matrix_is_a_matrix_of_parameters_and_outputs_per_index() {
    let s = spec(
        "sensitivity_matrix",
        json!({"parameters": ["k1", "k2", "k3"], "method": "sobol",
               "outputs": [{"name": "objective", "S1": [0.06, null, 0.01], "ST": [0.07, null, 0.02]},
                           {"name": "A", "S1": [0.01, 0.08, 0.0], "ST": [0.02, 0.09, 0.03]}]}),
    );
    let plots = s["plots"].as_array().unwrap();
    assert_eq!(plots.len(), 2);
    for (k, (key, title)) in [("S1", "S1"), ("ST", "ST")].into_iter().enumerate() {
        let heat = &elements(&s, k)[0];
        assert_eq!(heat["id"], key);
        assert_eq!(heat["kind"], "heatmap");
        assert_eq!(heat["cells"], "circle");
        assert_eq!(heat["rows"], json!(["k1", "k2", "k3"]));
        assert_eq!(heat["columns"], json!(["objective", "A"]));
        // the scale to the largest index rounded up to 0.1, one for both matrices
        assert_eq!(heat["scale"]["name"], "blues");
        assert_eq!(heat["scale"]["low"], 0.0);
        assert_eq!(heat["scale"]["high"], 0.1);
        assert!(plots[k]["title"].as_str().unwrap().ends_with(title));
        assert_eq!(plots[k]["y"]["ticks_visible"] != false, k == 0);
    }
    let first = &elements(&s, 0)[0];
    assert_eq!(numbers(&first["values"][0]), vec![0.06, 0.01]);
    assert_eq!(first["text"][0][0], "0.06");
    // a parameter without an index is a cell marked n/a
    assert_eq!(first["text"][1][0], "n/a");
    let bar = &plots[1]["colorbar"];
    assert_eq!(bar["label"], "Sobol index");
    assert_eq!(
        numbers(&bar["ticks"]),
        vec![0.0, 0.02, 0.04, 0.06, 0.08, 0.1]
    );
    assert!(plots[0]["colorbar"].is_null());
}

/// The effects of Morris have the units of their output: the discs are the effects relative to
/// the largest of their output, the cells the effects themselves.
#[test]
fn sensitivity_matrix_of_morris_is_relative_to_the_largest_effect_of_an_output() {
    let s = spec(
        "sensitivity_matrix",
        json!({"parameters": ["k1", "k2"], "method": "morris",
               "outputs": [{"name": "objective", "mu_star": [1024.0, 256.0], "sigma": [10.0, 40.0]},
                           {"name": "A", "mu_star": [0.47, 0.094], "sigma": [0.2, 0.1]}]}),
    );
    let mu = &elements(&s, 0)[0];
    assert_eq!(mu["id"], "mu_star");
    assert_eq!(numbers(&mu["values"][0]), vec![1.0, 1.0]);
    assert_eq!(numbers(&mu["values"][1]), vec![0.25, 0.2]);
    assert_eq!(mu["text"][0], json!(["1000", "0.47"]));
    assert_eq!(mu["text"][1], json!(["260", "0.094"]));
    let sigma = &elements(&s, 1)[0];
    assert_eq!(numbers(&sigma["values"][1]), vec![1.0, 0.5]);
    assert_eq!(sigma["scale"]["high"], 1.0);
}

#[test]
fn an_empty_sensitivity_matrix_says_so() {
    for (input, note) in [
        (json!({"parameters": ["k1"], "outputs": []}), "no outputs"),
        (
            json!({"parameters": [], "outputs": [{"name": "A", "S1": [], "ST": []}]}),
            "no parameters",
        ),
    ] {
        let s = spec("sensitivity_matrix", input);
        assert_eq!(s["plots"].as_array().unwrap().len(), 1);
        assert!(texts(&s, 0).contains(&note.to_owned()), "{note}");
    }
}

#[test]
fn unknown_plots_and_wrong_inputs_are_refused_with_their_path() {
    let error = sbmlsim_fitplots::build("pie", "{}").unwrap_err();
    assert!(error.to_string().contains("waterfall"), "{error}");
    let error =
        sbmlsim_fitplots::build("waterfall", r#"{"runs": [{"objective": "x"}]}"#).unwrap_err();
    assert!(error.to_string().contains("runs[0].objective"), "{error}");
}

#[test]
fn the_converged_statuses_are_the_ones_of_the_optimizers() {
    assert_eq!(sbmlsim_fitplots::input::CONVERGED, sbmlsim_fit::CONVERGED);
}

#[test]
fn an_evaluation_without_experiments_draws_no_legend_of_them() {
    let mut e = evaluation();
    for m in e["measurements"].as_array_mut().unwrap() {
        m["experimentId"] = json!("");
    }
    let s = spec("goodness_of_fit", e.clone());
    assert_eq!(
        s["legends"][0]["groups"],
        json!(["line:identity", "line:twofold", "noise:interval"])
    );
    assert!(s["legends"][0].get("title").is_none());
    // the observables of a single experiment: black data and the best fit
    let o = spec("observables", e);
    let data = &of_group(&o, 0, "data_0_0")[0];
    assert_eq!(data["style"]["color"], "#000000");
    assert_eq!(data["label"], "data");
    assert_eq!(
        o["legends"][0]["groups"],
        json!(["data", "fit", "noise:interval"])
    );
}

#[test]
fn bland_altman_states_fold_factors_in_two_decimals() {
    let s = spec("bland_altman", evaluation());
    let text = texts(&s, 0)
        .into_iter()
        .find(|t| t.starts_with("bias"))
        .unwrap();
    assert_eq!(text, "bias 1.05x\nLoA 0.89-1.24x\nn = 3");
}

#[test]
fn residual_boxes_have_no_outliers_of_their_own_since_every_point_is_drawn() {
    let mut e = evaluation();
    for k in 0..8 {
        e["measurements"].as_array_mut().unwrap().push(
            json!({"observableId": "A", "experimentId": "e1", "time": 3 + k, "measurement": 1.0}),
        );
        e["simulated"]
            .as_array_mut()
            .unwrap()
            .push(json!(if k == 0 { 50.0 } else { 1.0 }));
        e["sigma"].as_array_mut().unwrap().push(json!(0.1));
    }
    let s = spec("residual_boxplot", e);
    for b in elements(&s, 0).iter().filter(|e| e["kind"] == "box") {
        assert_eq!(b["stats"][0]["outliers"], json!([]));
    }
}

#[test]
fn cost_bars_are_linear_unless_they_span_two_decades() {
    let s = spec("cost_bar", evaluation());
    assert_eq!(s["plots"][0]["x"]["scale"], "linear");
    assert_eq!(s["plots"][0]["x"]["min"], 0.0);
    let mut e = evaluation();
    e["simulated"][3] = json!(10.001);
    e["simulated"][4] = json!(20.001);
    e["simulated"][5] = json!(40.001);
    let wide = spec("cost_bar", e);
    assert_eq!(wide["plots"][0]["x"]["scale"], "log");
}

/// The pixel of a value of a scale of a plot, from its left edge.
fn pixel(value: f64, scale: &sbmlsim_plot::Scale, rect: &sbmlsim_plot::PixelRect) -> f64 {
    let t = |v: f64| {
        if scale.kind == sbmlsim_plot::AxisScale::Log {
            v.log10()
        } else {
            v
        }
    };
    rect.x + (t(value) - t(scale.low)) / (t(scale.high) - t(scale.low)) * rect.width
}

/// The shares fit into their panel at the width of the builder and at the width the figure is
/// drawn at, much narrower than the builder's (a card of a phone) or wider.
#[test]
fn the_shares_of_the_cost_bars_fit_into_their_panel() {
    let mut wide = evaluation();
    wide["simulated"][3] = json!(10.001);
    wide["simulated"][4] = json!(20.001);
    wide["simulated"][5] = json!(40.001);
    let mut inputs = Vec::new();
    for e in [evaluation(), wide] {
        for width in [
            None,
            Some(1200.0),
            Some(450.0),
            Some(360.0),
            Some(330.0),
            Some(300.0),
            Some(280.0),
        ] {
            let mut e = e.clone();
            if let Some(width) = width {
                e["width"] = json!(width);
            }
            inputs.push((e, width));
        }
    }
    for (e, width) in inputs {
        let text = sbmlsim_fitplots::build("cost_bar", &e.to_string()).unwrap();
        let figure = sbmlsim_plot::parse(&text).unwrap();
        let geometry = sbmlsim_plot::geometry(&figure);
        let plot = &geometry.plots[0];
        let s: Value = serde_json::from_str(&text).unwrap();
        if let Some(width) = width {
            assert_eq!(s["width"], json!(width));
        }
        // the room for the shares leaves the longest bar at least 0.4 of the panel
        let longest = numbers(&of_group(&s, 0, "cost")[0]["height"])
            .into_iter()
            .fold(f64::NAN, f64::max);
        let length = pixel(longest, &plot.x, &plot.rect) - plot.rect.x;
        assert!(
            length >= 0.4 * plot.rect.width - 0.5,
            "{width:?}: the longest bar is {length} of the panel of {}",
            plot.rect.width
        );
        for t in elements(&s, 0).iter().filter(|e| e["kind"] == "text") {
            let at = pixel(t["x"].as_f64().unwrap(), &plot.x, &plot.rect);
            let width = sbmlsim_plot::text_width(t["text"].as_str().unwrap(), 10.0);
            // a share inside its bar ends at its right end and starts inside the panel
            let start = if t["anchor"] == "end" { at - width } else { at };
            assert!(
                start >= plot.rect.x,
                "{} starts left of the panel",
                t["text"]
            );
            assert!(
                start + width <= plot.rect.x + plot.rect.width,
                "{} ends at {} beyond the panel at {}",
                t["text"],
                start + width,
                plot.rect.x + plot.rect.width
            );
        }
    }
}

#[test]
fn error_bars_longer_than_the_span_of_the_values_leave_the_axis_of_the_observables() {
    let mut e = evaluation();
    e["sigma"] = json!([100.0, 100.0, 100.0, 100.0, 100.0, 100.0]);
    let s = spec("observables", e);
    let max = s["plots"][0]["y"]["max"].as_f64().unwrap();
    let min = s["plots"][0]["y"]["min"].as_f64().unwrap();
    assert!(
        max > 4.4 && max < 6.0 && min < 1.0 && min > 0.0,
        "{min} {max}"
    );
    // error bars longer than the span of the values of their panel are left out, and the values
    // alone set the axis
    assert!(of_group(&s, 0, "data_0_0")[0].get("yerr").is_none());
}

#[test]
fn an_empty_panel_has_no_ticks_and_no_grid() {
    let empty = json!({"measurements": [], "simulated": []});
    for (plot, input) in [
        ("waterfall", json!({"runs": []})),
        ("traces", json!({"runs": [{"objective": 1.0}]})),
        ("goodness_of_fit", empty.clone()),
        ("bland_altman", empty.clone()),
        ("residual_boxplot", empty.clone()),
        ("cost_bar", empty.clone()),
        ("observables", empty),
        (
            "parameters",
            json!({"parameters": [], "lower": [], "upper": [], "x": []}),
        ),
        ("profiles", json!({"threshold": 1.0, "profiles": []})),
        ("correlation", json!({"parameters": [], "matrix": []})),
        ("sensitivity", json!({"parameters": [], "outputs": []})),
    ] {
        let s = spec(plot, input);
        for axis in ["x", "y"] {
            let a = &s["plots"][0][axis];
            assert_eq!(a["ticks_visible"], false, "{plot} {axis}: {a}");
            assert_eq!(a["grid"], false, "{plot} {axis}: {a}");
        }
    }
}

#[test]
fn r_squared_is_the_coefficient_of_determination_of_the_prediction() {
    // a prediction ten times the measurements correlates perfectly and determines nothing
    let e = json!({
        "measurements": [
            {"observableId": "a", "time": 0, "measurement": 1.0},
            {"observableId": "a", "time": 1, "measurement": 2.0},
            {"observableId": "a", "time": 2, "measurement": 4.0},
        ],
        "simulated": [10.0, 20.0, 40.0],
    });
    let s = spec("goodness_of_fit", e);
    let text = texts(&s, 0)
        .into_iter()
        .find(|t| t.starts_with("n = "))
        .unwrap();
    // 1 - SSE / SST = 1 - (81 + 324 + 1296) / (14 / 3 * 2) = -363.5
    assert_eq!(text, "n = 3\nR² = -363.50\nRMSE 23.8\nMAE 21\nBias 21");
}

#[test]
fn a_panel_of_another_kind_shows_its_own_axis_labels() {
    // `a` is positive and drawn as a log ratio, `b` has a zero and is drawn as a difference
    let e = json!({
        "measurements": [
            {"observableId": "a", "time": 0, "measurement": 1.0},
            {"observableId": "a", "time": 1, "measurement": 2.0},
            {"observableId": "b", "time": 0, "measurement": 0.0},
            {"observableId": "b", "time": 1, "measurement": 2.0},
        ],
        "simulated": [1.1, 1.9, 0.1, 2.2],
    });
    let s = spec("bland_altman", e);
    let (a, b) = (&s["plots"][0], &s["plots"][1]);
    assert_ne!(a["y"]["label"], b["y"]["label"]);
    assert_ne!(b["y"]["label_visible"], false, "{}", b["y"]);
    assert_ne!(b["x"]["label_visible"], false, "{}", b["x"]);
    // panels of one kind share them: the second column hides its y label
    let s = spec("bland_altman", evaluation());
    assert_eq!(s["plots"][1]["y"]["label_visible"], false);
}

#[test]
fn a_curve_whose_times_and_values_differ_in_length_is_refused_by_name() {
    let mut e = evaluation();
    e["curves"] = json!([{"observable": "A", "experiment": "e1", "time": [0, 1], "values": [1]}]);
    let error = sbmlsim_fitplots::build("observables", &e.to_string()).unwrap_err();
    assert!(
        matches!(error, sbmlsim_fitplots::FitPlotError::Inconsistent { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("A in e1"), "{error}");
}

#[test]
fn a_curve_of_no_experiment_is_the_one_of_measurements_of_no_experiment() {
    let e = json!({
        "measurements": [
            {"observableId": "a", "experimentId": "", "time": 0, "measurement": 1.0},
            {"observableId": "a", "experimentId": "", "time": 1, "measurement": 2.0},
        ],
        "simulated": [1.1, 1.9],
        "curves": [{"observable": "a", "experiment": "", "time": [0, 0.5, 1], "values": [1, 1.5, 2]}],
    });
    let s = spec("observables", e);
    let fit = of_group(&s, 0, "fit_0_0");
    assert_eq!(fit[0]["x"].as_array().unwrap().len(), 3, "{}", fit[0]);
}

#[test]
fn a_profile_between_equal_bounds_spans_its_values() {
    let input = json!({"threshold": 12.0, "profiles": [{
        "parameter": "k", "values": [0.5, 1.0, 2.0], "objectives": [13.0, 10.0, 13.0],
        "scale": "log10", "lower": 0.0, "upper": 0.0,
    }]});
    let s = spec("profiles", input);
    let x = &s["plots"][0]["x"];
    assert!(
        x["min"].as_f64().unwrap() <= 0.5 && x["max"].as_f64().unwrap() >= 2.0,
        "{x}"
    );
}

#[test]
fn bland_altman_of_tiny_values_draws_their_ratios() {
    let e = json!({
        "measurements": [
            {"observableId": "a", "time": 0, "measurement": 1e-200},
            {"observableId": "a", "time": 1, "measurement": 2e-200},
        ],
        "simulated": [1.1e-200, 1.8e-200],
    });
    let s = spec("bland_altman", e);
    let text = texts(&s, 0)
        .into_iter()
        .find(|t| t.starts_with("bias"))
        .unwrap();
    assert!(!text.contains("NaN"), "{text}");
    assert!(s["plots"][0]["x"]["min"].as_f64().unwrap() > 0.0);
}

#[test]
fn cost_bar_counts_every_measurement_of_a_group() {
    let mut e = evaluation();
    e["simulated"][1] = Value::Null;
    let s = spec("cost_bar", e);
    let counts = &of_group(&s, 1, "count")[0]["height"];
    assert_eq!(counts, &json!([3.0, 3.0]));
}

#[test]
fn a_best_fit_is_at_a_bound_only_on_a_finite_side() {
    let input = json!({
        "parameters": ["k"], "lower": [0.0], "upper": ["Infinity"],
        "x": [5.0], "nominal": [1.0], "scales": ["lin"],
    });
    let s = spec("parameters", input);
    assert!(of_group(&s, 0, "at_bound").is_empty(), "{}", s["plots"][0]);
}

#[test]
fn the_axis_of_sensitivity_holds_every_error_bar() {
    let input = json!({"parameters": ["a", "b"], "outputs": [{
        "name": "y", "S1": [-0.1, 0.2], "ST": [0.5, 0.9], "ST_conf": [0.05, 0.4],
        "S1_conf": [0.2, 0.0],
    }]});
    let s = spec("sensitivity", input);
    let x = &s["plots"][0]["x"];
    assert!(x["min"].as_f64().unwrap() <= -0.3, "{x}");
    assert!(x["max"].as_f64().unwrap() >= 1.3, "{x}");
}

#[test]
fn morris_draws_mu_star_and_sigma_per_output() {
    let s = spec(
        "sensitivity",
        json!({"parameters": ["k1", "k2"], "method": "morris",
               "outputs": [{"name": "objective", "mu": [-80.0, 2.0], "muStar": [120.0, null],
                            "sigma": [150.0, null], "muStarConf": [30.0, null]}]}),
    );
    let mu_star = &of_group(&s, 0, "mu_star")[0];
    assert_eq!(mu_star["style"]["color"], "#2a78d6");
    assert_eq!(numbers(&mu_star["height"])[0], 120.0);
    assert_eq!(numbers(&mu_star["err"])[0], 30.0);
    assert_eq!(of_group(&s, 0, "sigma")[0]["style"]["color"], "#eb6834");
    assert!(texts(&s, 0).contains(&"n/a".to_owned()));
    let x = &s["plots"][0]["x"];
    assert_eq!(x["label"], "Elementary effect (\u{3bc}* and \u{3c3})");
    // the error bars in black, which the colours of a dark page replace
    assert_eq!(mu_star["error_color"], "#000000");
    assert!(x["max"].as_f64().unwrap() >= 150.0, "{x}");
    assert_eq!(s["legends"][0]["groups"], json!(["mu_star", "sigma"]));
    // the effects of Morris below 1 keep their own scale, not the one of the indices of Sobol
    let small = spec(
        "sensitivity",
        json!({"parameters": ["k1"], "method": "morris",
               "outputs": [{"name": "y", "mu_star": [0.002], "sigma": [0.004]}]}),
    );
    let max = small["plots"][0]["x"]["max"].as_f64().unwrap();
    assert!((0.004..0.005).contains(&max), "{max}");
    let error = sbmlsim_fitplots::build(
        "sensitivity",
        &json!({"parameters": ["k1"], "method": "morris",
                "outputs": [{"name": "y", "S1": [0.1], "ST": [0.2]}]})
        .to_string(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("mu_star"), "{error}");
}

/// An output of the same value at every sample has indices of zero, which say nothing of the
/// parameters: its panel says that it does not vary instead of drawing no bars.
#[test]
fn an_output_without_variance_says_so() {
    for (method, output) in [
        (
            "sobol",
            json!({"name": "y", "S1": [0.0, 0.0], "ST": [0.0, 0.0],
                   "S1_conf": [0.0, 0.0], "ST_conf": [0.0, 0.0]}),
        ),
        (
            "morris",
            json!({"name": "y", "mu_star": [0.0, 0.0], "sigma": [0.0, 0.0]}),
        ),
    ] {
        let s = spec(
            "sensitivity",
            json!({"parameters": ["k1", "k2"], "method": method, "outputs": [output]}),
        );
        assert_eq!(
            texts(&s, 0),
            vec!["The output does not vary\nover the samples".to_owned()],
            "{method}"
        );
        assert!(of_group(&s, 0, "S1").is_empty() && of_group(&s, 0, "mu_star").is_empty());
        assert_eq!(s["plots"][0]["y"]["categories"], json!(["k1", "k2"]));
        assert!(s.get("legends").is_none_or(Value::is_null), "{method}");
    }
}

/// The traces show every decade of their costs: a fit from a far start spans more than the six
/// decades a log axis shows by default.
#[test]
fn traces_show_every_decade_of_their_costs() {
    let far = json!([
        {"objective": 12.0, "status": "SolverConverged", "trace": [1e14, 1e9, 1e4, 15.0]},
        {"objective": 14.0, "status": "SolverConverged", "trace": [300.0, 20.0, 17.0]},
    ]);
    let s = spec("traces", json!({ "runs": far }));
    assert_eq!(s["plots"][0]["y"]["scale"], "log");
    // from 15 to 1e14: ceil(log10(1e14 / 15)) + 1
    assert_eq!(s["plots"][0]["y"]["max_decades"], 14.0);
    // a linear axis has no decades
    let negative = json!([{"objective": -3.0, "status": "SolverConverged", "trace": [5.0, -3.0]}]);
    assert!(
        spec("traces", json!({ "runs": negative }))["plots"][0]["y"]
            .get("max_decades")
            .is_none()
    );
}

/// The measurements of Perelson 1996, whose noise is log-normal, with a prediction off by a
/// factor at every one and the sigma of the logarithm of a measurement.
fn lognormal(factor: f64, sigma: f64) -> (Vec<Value>, Vec<f64>, Vec<f64>) {
    let measured = [
        1.029e6, 1.071e6, 1.074e6, 1.127e6, 1.172e6, 1.217e6, 1.252e6, 1.257e6, 1.348e6, 1.551e6,
        1.586e6, 1.627e6, 1.705e6, 1.772e6, 1.866e6, 1.876e6,
    ];
    let rows = measured
        .iter()
        .enumerate()
        .map(|(k, m)| json!({"observableId": "V", "experimentId": "e", "time": k as f64, "measurement": m}))
        .collect();
    let simulated = measured.iter().map(|m| m * factor).collect();
    (rows, simulated, vec![sigma; measured.len()])
}

/// The weighted residuals of a log-normal noise are the ones of the logarithms, as PEtab takes
/// them: `(ln y - ln f(x)) / sigma`, from the table of the observables or from every row.
#[test]
fn residuals_of_a_log_normal_noise_are_the_ones_of_the_logarithms() {
    let (rows, simulated, sigma) = lognormal(1.5, 0.5);
    let observables = json!([{"observableId": "V", "noiseDistribution": "log-normal"}]);
    let input = json!({"measurements": rows, "simulated": simulated, "sigma": sigma, "observables": observables});
    let s = spec("residual_boxplot", input.clone());
    let expected = (1.0_f64 / 1.5).ln() / 0.5;
    for r in numbers(&of_group(&s, 0, "points_0")[0]["y"]) {
        assert!((r - expected).abs() < 1e-12, "{r} is no {expected}");
    }
    assert_eq!(
        s["plots"][0]["y"]["label"],
        "Standardized residual (ln y - ln f(x)) / SD"
    );
    let cost = spec("cost_bar", input);
    let height = numbers(&of_group(&cost, 0, "cost")[0]["height"])[0];
    assert!(
        (height - 16.0 * expected * expected).abs() < 1e-9,
        "{height}"
    );
    assert_eq!(
        cost["plots"][0]["x"]["label"],
        "Cost Σ ((ln y - ln f(x)) / σ)²"
    );

    // the distribution of a row of the measurements, a normal noise the same as none
    let per_row: Vec<Value> = lognormal(1.5, 0.5)
        .0
        .into_iter()
        .map(|mut row| {
            row["noiseDistribution"] = json!("log-normal");
            row
        })
        .collect();
    let same = spec(
        "residual_boxplot",
        json!({"measurements": per_row, "simulated": simulated, "sigma": sigma}),
    );
    assert_eq!(same["plots"][0]["elements"], s["plots"][0]["elements"]);
    let normal = json!([{"observableId": "V", "noiseDistribution": "normal"}]);
    let plain = spec(
        "residual_boxplot",
        json!({"measurements": rows_of(&per_row, ""), "simulated": simulated, "sigma": sigma, "observables": normal}),
    );
    assert_eq!(
        plain["plots"][0]["y"]["label"],
        "Standardized residual (y - f(x)) / SD"
    );
}

/// The rows with another distribution of their noise.
fn rows_of(rows: &[Value], noise: &str) -> Vec<Value> {
    rows.iter()
        .map(|row| {
            let mut row = row.clone();
            row["noiseDistribution"] = json!(noise);
            row
        })
        .collect()
}

/// A measurement or a prediction which is not positive has no logarithm: its residual is none,
/// and an unknown distribution is refused by its name.
#[test]
fn a_log_normal_noise_of_values_which_are_not_positive_and_an_unknown_one() {
    let (mut rows, mut simulated, sigma) = lognormal(1.5, 0.5);
    rows[0]["measurement"] = json!(0.0);
    simulated[1] = -2.0;
    let observables = json!([{"observableId": "V", "noiseDistribution": "log-laplace"}]);
    let s = spec(
        "residual_boxplot",
        json!({"measurements": rows, "simulated": simulated, "sigma": sigma, "observables": observables}),
    );
    assert_eq!(numbers(&of_group(&s, 0, "points_0")[0]["y"]).len(), 14);
    let unknown = json!([{"observableId": "V", "noiseDistribution": "log10-normal"}]);
    let error = sbmlsim_fitplots::build(
        "cost_bar",
        &json!({"measurements": rows, "simulated": simulated, "observables": unknown}).to_string(),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("log10-normal"), "{error}");
}

/// The data of a log-normal noise have the error bars of its sigma on the logarithm, from
/// `y e^-σ` to `y e^σ`.
#[test]
fn error_bars_of_a_log_normal_noise_are_multiplicative() {
    let (rows, simulated, sigma) = lognormal(1.1, 0.1);
    let observables = json!([{"observableId": "V", "noiseDistribution": "log-normal"}]);
    let s = spec(
        "observables",
        json!({"measurements": rows, "simulated": simulated, "sigma": sigma, "observables": observables}),
    );
    let data = &of_group(&s, 0, "data")[0];
    let low = numbers(&data["yerr"]["low"]);
    let high = numbers(&data["yerr"]["high"]);
    let y = 1.029e6;
    assert!(
        (low[0] - y * (1.0 - (-0.1_f64).exp())).abs() < 1e-6,
        "{}",
        low[0]
    );
    assert!(
        (high[0] - y * (0.1_f64.exp() - 1.0)).abs() < 1e-6,
        "{}",
        high[0]
    );
}

/// Residuals equal to within rounding give box statistics in their order: the whiskers end at
/// the box at least, as matplotlib's `boxplot_stats` gives them.
#[test]
fn box_statistics_of_residuals_equal_to_within_rounding_are_ordered() {
    let a = -0.095_310_179_804_325_66;
    let b = -0.095_310_179_804_323_88;
    let mut residuals = vec![a; 12];
    residuals.extend([b; 4]);
    let rows: Vec<Value> = (0..16)
        .map(|k| json!({"observableId": "V", "time": k as f64, "measurement": 0.0}))
        .collect();
    let simulated: Vec<f64> = residuals.iter().map(|r| -r).collect();
    let s = spec(
        "residual_boxplot",
        json!({"measurements": rows, "simulated": simulated}),
    );
    let stats = &of_group(&s, 0, "box_0")[0]["stats"][0];
    let order: Vec<f64> = ["low_whisker", "q1", "median", "q3", "high_whisker"]
        .iter()
        .map(|k| stats[k].as_f64().unwrap())
        .collect();
    assert!(order.windows(2).all(|w| w[0] <= w[1]), "{order:?}");
}

/// The share of a bar which reaches the end of the axis is inside the bar, so a narrower
/// figure than the builder's does not cut it off; a short bar has it at its right.
#[test]
fn the_share_of_a_long_bar_is_inside_it() {
    let rows = json!([
        {"observableId": "long", "time": 0.0, "measurement": 0.0},
        {"observableId": "short", "time": 0.0, "measurement": 0.0},
    ]);
    let s = spec(
        "cost_bar",
        json!({"measurements": rows, "simulated": [10.0, 1.0]}),
    );
    let share = |k: usize| of_group(&s, 0, &format!("share_{k}"))[0].clone();
    let long = share(0);
    assert_eq!(long["anchor"], "end");
    assert_eq!(long["style"]["color"], "#ffffff");
    assert!(long["x"].as_f64().unwrap() < 100.0);
    let short = share(1);
    assert_eq!(short["anchor"], "start");
    assert!(short["x"].as_f64().unwrap() > 1.0);
}

/// The values of the parameters end inside their panel and the label of the axis inside the
/// figure, at the width of the builder and at narrower ones, which have a shorter label.
#[test]
fn the_values_of_the_parameters_fit_into_the_figure_at_its_width() {
    const LABEL: &str = "Position within the bounds, on the scale of the parameter";
    let input = json!({"parameters": ["sigma_s__Cveplasma_mid1oh", "LI__MID1OH2GLU_k", "k"],
                       "lower": [1e-3, 0.03, 1e-12], "upper": [10.0, 30.0, 1e12],
                       "x": [0.2373, 1.414, 123_456.7]});
    for width in [None, Some(470.0), Some(420.0), Some(360.0)] {
        let mut input = input.clone();
        if let Some(width) = width {
            input["width"] = json!(width);
        }
        let text = sbmlsim_fitplots::build("parameters", &input.to_string()).unwrap();
        let figure = sbmlsim_plot::parse(&text).unwrap();
        let geometry = sbmlsim_plot::geometry(&figure);
        let plot = &geometry.plots[0];
        let s: Value = serde_json::from_str(&text).unwrap();
        for k in 0..3 {
            let t = &of_group(&s, 0, &format!("value_{k}"))[0];
            let at = pixel(t["x"].as_f64().unwrap(), &plot.x, &plot.rect);
            let end = at + sbmlsim_plot::text_width(t["text"].as_str().unwrap(), 10.0);
            assert!(
                end <= plot.rect.x + plot.rect.width,
                "{width:?}: {} ends at {end} beyond the panel at {}",
                t["text"],
                plot.rect.x + plot.rect.width
            );
        }
        // the room for the values leaves the bounds at least 0.4 of the panel
        let upper = pixel(1.0, &plot.x, &plot.rect) - plot.rect.x;
        assert!(
            upper >= 0.4 * plot.rect.width - 0.5,
            "{width:?}: the bounds take {upper} of the panel of {}",
            plot.rect.width
        );
        let label = s["plots"][0]["x"]["label"].as_str().unwrap();
        assert_eq!(label == LABEL, width.is_none(), "{width:?}: {label}");
        let half = sbmlsim_plot::text_width(label, 13.0) / 2.0;
        let centre = plot.rect.x + plot.rect.width / 2.0;
        assert!(
            centre - half >= 0.0 && centre + half <= geometry.width,
            "{width:?}: {label}"
        );
    }
}

/// The labels of the groups of the residuals are rotated for the width the figure is drawn at:
/// level at the builder's width, rotated on a narrow one, where they would overlap.
#[test]
fn the_labels_of_the_residual_groups_turn_for_the_width_drawn_at() {
    let mut e = evaluation();
    for (k, m) in e["measurements"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        m["observableId"] = json!(format!("group_{k}"));
    }
    let own = spec("residual_boxplot", e.clone());
    assert_eq!(own["plots"][0]["x"]["tick_rotation"], 0.0);
    let mut narrow = e;
    narrow["width"] = json!(200.0);
    let narrow = spec("residual_boxplot", narrow);
    assert_eq!(narrow["width"], 200.0);
    assert!(narrow["plots"][0]["x"]["tick_rotation"].as_f64().unwrap() > 0.0);
    // the turned labels take room below the panel, which the figure grows by
    assert!(narrow["height"].as_f64().unwrap() > own["height"].as_f64().unwrap());
}

/// The groups of the residuals are named by the label given, e.g. error groups for which the
/// observables of the measurements stand.
#[test]
fn the_axis_of_the_groups_has_the_label_given() {
    let mut e = evaluation();
    assert_eq!(
        spec("residual_boxplot", e.clone())["plots"][0]["x"]["label"],
        "Observable"
    );
    e["group_label"] = json!("Error group");
    assert_eq!(
        spec("residual_boxplot", e)["plots"][0]["x"]["label"],
        "Error group"
    );
    let empty = json!({"measurements": [], "simulated": [], "group_label": "Error group"});
    assert_eq!(
        spec("cost_bar", empty.clone())["plots"][0]["y"]["label"],
        "Error group"
    );
    assert_eq!(
        spec("residual_boxplot", empty)["plots"][0]["x"]["label"],
        "Error group"
    );
}

/// A width which is not a positive number is refused.
#[test]
fn a_width_is_a_positive_number() {
    for (plot, mut input) in [
        ("cost_bar", evaluation()),
        ("residual_boxplot", evaluation()),
        (
            "parameters",
            json!({"parameters": ["k"], "lower": [0.1], "upper": [10.0], "x": [1.0]}),
        ),
    ] {
        for width in [json!(0.0), json!(-360.0), json!("NaN"), json!("Infinity")] {
            input["width"] = width.clone();
            let error = sbmlsim_fitplots::build(plot, &input.to_string()).unwrap_err();
            assert!(
                error.to_string().contains("is not a positive number"),
                "{plot} {width}: {error}"
            );
        }
        // a number as a text, as every number of an input
        input["width"] = json!("480");
        let s = spec(plot, input);
        assert_eq!(s["width"], 480.0);
    }
}

/// A sampling of two parameters, the first on log10, in the form of Rust: two chains of the
/// posterior and a tempered one, a burn-in of 2.
fn sampling() -> Value {
    json!({
        "contract": "sample/1",
        "parameters": ["k1", "k2"],
        "scales": ["log10", "lin"],
        "chains": [
            {"x": [[9.0, 9.0], [9.0, 9.0], [0.0, 1.0], [0.5, 2.0], [1.0, 3.0]],
             "log_posterior": [-50.0, -40.0, -2.0, -1.0, "NaN"], "beta": 1.0},
            {"x": [[9.0, 9.0], [9.0, 9.0], [1.0, 3.0], [0.5, 2.0], [0.0, 1.0]],
             "log_posterior": [-50.0, -40.0, -3.0, -1.5, -2.0], "beta": 1.0},
            {"x": [[7.0, 7.0], [7.0, 7.0], [7.0, 7.0], [7.0, 7.0], [7.0, 7.0]],
             "log_posterior": [-9.0, -9.0, -9.0, -9.0, -9.0], "beta": 0.25}
        ],
        "diagnostics": {"burn_in": 2, "converged": true},
        "best": [3.0, 2.0],
        "true": [10.0, -7.0]
    })
}

#[test]
fn chains_trace_the_log_posterior_and_every_parameter_of_the_chains_of_the_posterior() {
    let s = spec("chains", sampling());
    let plots = s["plots"].as_array().unwrap();
    assert_eq!(plots.len(), 3, "the log posterior and two parameters");
    let titles: Vec<&str> = plots.iter().map(|p| p["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["log posterior", "log10(k1)", "k2"]);
    // the tempered chain is no chain of the posterior
    let chains = of_group(&s, 1, "chain_0").len() + of_group(&s, 1, "chain_1").len();
    assert_eq!(chains, 2);
    assert!(of_group(&s, 1, "chain_2").is_empty());
    // a NaN log posterior is left out of its trace
    let trace = of_group(&s, 0, "chain_0")[0];
    assert_eq!(numbers(&trace["x"]), [0.0, 1.0, 2.0, 3.0]);
    assert_eq!(of_group(&s, 1, "burn_in")[0]["value"], 2.0);
    // the best and the true value in the space of the sampling
    let best = of_group(&s, 1, "best")[0]["value"].as_f64().unwrap();
    assert!((best - 3f64.log10()).abs() < 1e-15);
    assert_eq!(of_group(&s, 1, "true")[0]["value"], 1.0);
    assert_eq!(of_group(&s, 2, "true")[0]["value"], -7.0);
}

#[test]
fn chains_thin_a_long_chain_to_max_points() {
    let x: Vec<Value> = (0..1000).map(|i| json!([f64::from(i)])).collect();
    let s = spec(
        "chains",
        json!({"parameters": ["p"], "chains": [{"x": x}], "max_points": 100}),
    );
    // without log posteriors the panel of the parameter is the only one
    assert_eq!(s["plots"].as_array().unwrap().len(), 1);
    let trace = numbers(&of_group(&s, 0, "chain_0")[0]["x"]);
    assert_eq!(trace.len(), 100);
    assert_eq!(trace[1], 10.0);
}

#[test]
fn marginals_are_densities_of_the_samples_after_the_burn_in() {
    let mut input = sampling();
    input["bins"] = json!(4);
    let s = spec("marginals", input);
    let histogram = of_group(&s, 0, "marginal_0")[0];
    let edges = numbers(&histogram["edges"]);
    let counts = numbers(&histogram["counts"]);
    assert_eq!((edges.len(), counts.len()), (5, 4));
    // the six samples after the burn-in, 9 and 7 of the burn-in and the tempered chain left out
    assert!(edges[4] < 7.0);
    let integral: f64 = counts.iter().map(|c| c * (edges[1] - edges[0])).sum();
    assert!((integral - 1.0).abs() < 1e-12, "{integral}");
    // the true value of k2, -7, widens the axis to hold it
    assert!(numbers(&of_group(&s, 1, "marginal_1")[0]["edges"])[0] < -7.0);
}

#[test]
fn pairs_draw_a_corner_of_densities_and_points() {
    let s = spec("pairs", sampling());
    let ids: Vec<&str> = s["plots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["pair_0_0", "pair_1_0", "pair_1_1"]);
    let points = of_group(&s, 1, "pair_1_0")[0];
    assert_eq!(numbers(&points["x"]), [0.0, 0.5, 1.0, 1.0, 0.5, 0.0]);
    assert_eq!(numbers(&points["y"]), [1.0, 2.0, 3.0, 3.0, 2.0, 1.0]);
    let truth = of_group(&s, 1, "true_1_0")[0];
    assert_eq!(
        (numbers(&truth["x"]), numbers(&truth["y"])),
        (vec![1.0], vec![-7.0])
    );
}

#[test]
fn pairs_as_a_histogram_share_one_scale_with_its_bar_in_the_corner() {
    let mut input = sampling();
    input["kind"] = json!("histogram");
    input["bins"] = json!(2);
    let s = spec("pairs", input);
    let heatmap = of_group(&s, 1, "pair_1_0")[0];
    let values: Vec<Vec<f64>> = heatmap["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(numbers)
        .collect();
    let total: f64 = values.iter().flatten().sum();
    assert!((total - 1.0).abs() < 1e-12);
    let bar = s["plots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "shares")
        .expect("the plot of the colour bar");
    assert_eq!(
        (bar["row"].as_u64(), bar["column"].as_u64()),
        (Some(0), Some(1))
    );
    assert_eq!(bar["colorbar"]["scale"]["high"], heatmap["scale"]["high"]);
}

#[test]
fn sample_plots_read_the_form_of_python_and_refuse_what_does_not_fit() {
    let python = json!({
        "parameters": ["a"],
        "x": [[[1.0], [2.0]], [[3.0], [4.0]]],
        "log_posterior": [[-1.0, -2.0], [-3.0, -4.0]],
        "betas": [1.0, 0.5],
    });
    let s = spec("chains", python);
    assert_eq!(numbers(&of_group(&s, 1, "chain_0")[0]["y"]), [1.0, 2.0]);
    assert!(of_group(&s, 1, "chain_1").is_empty());
    for (input, error) in [
        (json!({"parameters": ["a"]}), "no chains"),
        (
            json!({"parameters": ["a"], "chains": [{"x": [[1.0, 2.0]]}]}),
            "a sample of 2 values",
        ),
        (
            json!({"parameters": ["a"], "chains": [], "show": ["b"]}),
            "show names b",
        ),
        (
            json!({"parameters": ["a"], "chains": [], "best": [1.0, 2.0]}),
            "values of best",
        ),
        (
            json!({"parameters": ["a"], "chains": [], "scales": ["ln10"]}),
            "the scale 'ln10'",
        ),
        (
            json!({"parameters": ["a"], "chains": [], "bins": 0}),
            "one bin",
        ),
    ] {
        let e = sbmlsim_fitplots::build("marginals", &input.to_string()).unwrap_err();
        assert!(e.to_string().contains(error), "{e}");
    }
}

/// The ends of the error bars of the data of the plot `k`, below and above every value; with
/// `log` a lower end at or below zero, which a logarithmic axis has no place for, is left out.
fn error_bar_ends(spec: &Value, k: usize, log: bool) -> Vec<f64> {
    let mut ends = Vec::new();
    for e in elements(spec, k) {
        let Some(yerr) = e.get("yerr") else { continue };
        let y = numbers(&e["y"]);
        let (low, high) = if yerr.is_array() {
            (numbers(yerr), numbers(yerr))
        } else {
            (numbers(&yerr["low"]), numbers(&yerr["high"]))
        };
        for i in 0..y.len() {
            ends.push(y[i] + high[i]);
            if !log || y[i] - low[i] > 0.0 {
                ends.push(y[i] - low[i]);
            }
        }
    }
    ends.retain(|v| v.is_finite());
    ends
}

/// Every end of an error bar of the observables lies within the y axis of its panel, the data
/// of Boehm et al. near the top of their panels above all, on a linear and a logarithmic axis.
#[test]
fn the_y_axis_of_the_observables_holds_every_error_bar() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inputs");
    for case in ["observables__boehm", "observables__log_normal"] {
        let text = std::fs::read_to_string(root.join(format!("{case}.json"))).unwrap();
        let mut input: Value = serde_json::from_str(&text).unwrap();
        for log in [false, true] {
            input["log"] = json!(log);
            let s = spec("observables", input.clone());
            for (k, p) in s["plots"].as_array().unwrap().iter().enumerate() {
                let (min, max) = (
                    p["y"]["min"].as_f64().unwrap(),
                    p["y"]["max"].as_f64().unwrap(),
                );
                let ends = error_bar_ends(&s, k, log);
                assert!(!ends.is_empty(), "{case} {log} {k}: no error bars");
                for end in ends {
                    assert!(
                        min < end && end < max,
                        "{case} log {log} panel {k}: the end {end} of an error bar is beyond [{min}, {max}]"
                    );
                }
            }
        }
    }
}

/// On a logarithmic axis an error bar which reaches to zero or below runs off the bottom of its
/// panel, and one which reaches close to zero does not take the axis down by decades.
#[test]
fn error_bars_down_to_zero_leave_the_logarithmic_axis_of_the_observables() {
    let e = json!({
        "measurements": [
            {"observableId": "A", "time": 0, "measurement": 10.0},
            {"observableId": "A", "time": 1, "measurement": 20.0},
            {"observableId": "A", "time": 2, "measurement": 40.0},
        ],
        "simulated": [11.0, 19.0, 41.0],
        "sigma": [10.0, 19.999, 2.0],
        "log": true,
    });
    let s = spec("observables", e);
    let y = &s["plots"][0]["y"];
    let (min, max) = (y["min"].as_f64().unwrap(), y["max"].as_f64().unwrap());
    assert!(of_group(&s, 0, "data")[0].get("yerr").is_some());
    // the upper ends are held, the lower ends of 0 and 0.001 run off the bottom at a decade
    // below the values at most
    assert!(
        max > 42.0 && min > 0.0 && min >= 10.0 / 10.0 / 1.5 * 0.999,
        "{min} {max}"
    );
    assert!(min < 10.0 / 1.5, "{min}");
}

#[test]
fn agreement_scale_overrides_auto_and_counts_log_omissions() {
    for plot in ["goodness_of_fit", "bland_altman"] {
        let mut e = evaluation();
        e["simulated"][0] = json!(0);
        e["measurements"][1]["measurement"] = json!(-1);
        e["agreement_scale"] = json!("linear");
        let s = spec(plot, e.clone());
        assert_eq!(s["plots"][1]["x"]["scale"], "linear");
        e["agreement_scale"] = json!("log");
        let s = spec(plot, e.clone());
        assert_eq!(s["plots"][0]["x"]["scale"], "log");
        assert_eq!(s["plots"][0]["title"], "A (2 nonpositive omitted)");
        assert!(texts(&s, 0).iter().any(|t| t.contains("n = 1")));
        assert!(of_group(&s, 0, "line:limits").is_empty());
        e["simulated"][2] = json!(0);
        let s = spec(plot, e);
        assert_eq!(s["plots"][0]["title"], "A (3 nonpositive omitted)");
        assert!(texts(&s, 0).contains(&"no positive pairs".to_owned()));
    }
}

#[test]
fn noise_intervals_transform_observations_at_a_fixed_prediction() {
    let normal = 1.959_963_984_540_054;
    let laplace = 20_f64.ln();
    for (name, q, log, sd) in [
        ("normal", normal, false, 1.0),
        ("log-normal", normal, true, 1.0),
        ("laplace", laplace, false, 2_f64.sqrt()),
        ("log-laplace", laplace, true, 2_f64.sqrt()),
    ] {
        let mut e = json!({"measurements":[{"observableId":"y","measurement":5,"time":7,"noiseDistribution":name}],
            "simulated":[4],"sigma":[0.2],"curves":[{"observable":"y","time":[1,7,10],"values":[2,4,8]}]});
        let bounds = [-0.2 * q, 0.2 * q].map(|d| if log { 4.0 * d.exp() } else { 4.0 + d });
        let s = spec("observables", e.clone());
        let bar = of_group(&s, 0, "interval_0")[0];
        assert_eq!(numbers(&bar["x"]), vec![7., 7.]);
        let g = spec("goodness_of_fit", e.clone());
        let gof = of_group(&g, 0, "interval_0")[0];
        assert_eq!(numbers(&gof["y"]), vec![4., 4.]);
        let b = spec("bland_altman", e.clone());
        let ba = of_group(&b, 0, "interval_0")[0];
        e["agreement_scale"] = json!("linear");
        let l = spec("bland_altman", e.clone());
        let linear = of_group(&l, 0, "interval_0")[0];
        for (i, m) in bounds.into_iter().enumerate() {
            assert!((numbers(&bar["y"])[i] - m).abs() < 1e-12);
            assert!((numbers(&gof["x"])[i] - m).abs() < 1e-12);
            assert!((numbers(&ba["x"])[i] - (4.0 * m).sqrt()).abs() < 1e-12);
            assert!((numbers(&ba["y"])[i] - (4.0 / m).log10()).abs() < 1e-12);
            assert!((numbers(&linear["x"])[i] - (4.0 + m) / 2.0).abs() < 1e-12);
            assert!((numbers(&linear["y"])[i] - (4.0 - m)).abs() < 1e-12);
        }
        let s = spec("residual_boxplot", e);
        let expected = if log { 1.25_f64.ln() } else { 1.0 };
        assert!(
            (numbers(&of_group(&s, 0, "points_0")[0]["y"])[0] - expected / (0.2 * sd)).abs()
                < 1e-12
        );
        assert!((numbers(&of_group(&s, 0, "interval_0")[0]["to"])[0] - q / sd).abs() < 1e-12);
    }
}

#[test]
fn intervals_require_valid_scales_and_finite_predictions() {
    for plot in [
        "observables",
        "goodness_of_fit",
        "bland_altman",
        "residual_boxplot",
    ] {
        let mut e = evaluation();
        e["prediction_intervals"] = json!(false);
        assert!(of_group(&spec(plot, e.clone()), 0, "interval_0").is_empty());
        e["prediction_intervals"] = json!(true);
        e["sigma"] = json!([null, -1, 0, 1, 1, 1]);
        e["simulated"] = json!([1, 2, 4, null, "inf", "-inf"]);
        let s = spec(plot, e.clone());
        assert!(of_group(&s, 0, "interval_0").is_empty());
        assert!(of_group(&s, usize::from(plot != "residual_boxplot"), "interval_1").is_empty());
        e["sigma"] = json!([1]);
        assert!(sbmlsim_fitplots::build(plot, &e.to_string()).is_err());
        e["sigma"] = Value::Null;
        e["simulated"] = json!([1]);
        assert!(sbmlsim_fitplots::build(plot, &e.to_string()).is_err());
    }
}

#[test]
fn log_interval_extends_to_the_panel_edge_when_noise_crosses_zero() {
    let mut e = evaluation();
    e["sigma"][0] = json!(1.0);
    e["log"] = json!(true);
    for plot in ["observables", "goodness_of_fit", "bland_altman"] {
        let s = spec(plot, e.clone());
        let axis = if plot == "observables" { "y" } else { "x" };
        let line = of_group(&s, 0, "interval_0")[0];
        assert_eq!(line[axis][0], s["plots"][0][axis]["min"]);
        assert_eq!(line[axis][2], Value::Null);
    }
}

#[test]
fn mixed_noise_reference_limits_follow_each_residual() {
    let mut e = evaluation();
    e["measurements"][1]["noiseDistribution"] = json!("laplace");
    let s = spec("residual_boxplot", e);
    let bounds = numbers(&of_group(&s, 0, "interval_0")[0]["y"]);
    assert!((bounds[1] - 1.959_963_984_540_054).abs() < 1e-12);
    assert!((bounds[4] - 20_f64.ln() / 2_f64.sqrt()).abs() < 1e-12);
    assert_eq!(bounds[7], bounds[1]);
}

#[test]
fn dense_observation_bands_use_the_grid_noise_with_pointwise_fallback() {
    let mut e = evaluation();
    e["curves"] = json!([{"observable":"A","experiment":"e1","time":[0,0.5,1],"values":[1.1,1.5,1.9],
        "sigma":[0.1,0.3,0.1],"distribution":"log-laplace"}]);
    let s = spec("observables", e.clone());
    let band = of_group(&s, 0, "band_0_0")[0];
    assert_eq!(numbers(&band["x"]), [0., 0.5, 1.]);
    assert!((numbers(&band["from"])[1] - 1.5 * 20_f64.powf(-0.3)).abs() < 1e-12);
    assert!((numbers(&band["to"])[1] - 1.5 * 20_f64.powf(0.3)).abs() < 1e-12);
    assert_eq!(numbers(&of_group(&s, 0, "interval_0")[0]["x"]), [2., 2.]);
    e["curves"][0]["sigma"][1] = json!(null);
    let s = spec("observables", e.clone());
    assert!(of_group(&s, 0, "band_0_0").is_empty());
    assert_eq!(numbers(&of_group(&s, 0, "interval_0")[0]["x"]).len(), 8);
    e["curves"][0]["sigma"] = json!([1.0]);
    assert!(sbmlsim_fitplots::build("observables", &e.to_string()).is_err());
}
