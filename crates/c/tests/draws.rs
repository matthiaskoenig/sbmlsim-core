//! The draws of distrib in the targets of C: the C target runs inside the engine, which fills
//! the parameters of the draws as for `model.wasm`, so it draws the same numbers; the CUDA
//! target and the QFunction take no draws per point and refuse a model with draws.

use std::sync::OnceLock;

use sbmlsim_abi::draws::draw_unit;
use sbmlsim_abi::{IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest, Tolerance};
use sbmlsim_c::{CError, CModel, Library, generate, generate_cuda, generate_qfunction};
use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_engine::Engine;
use sbmlsim_host::Runtime;

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

/// The csymbol of the distribution `name` of distrib applied to the numbers `args`.
fn draw(name: &str, args: &[&str]) -> String {
    let args: String = args.iter().map(|a| format!("<cn>{a}</cn>")).collect();
    format!(
        r#"<apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/{name}">{name}</csymbol>{args}</apply>"#
    )
}

/// The decay `x' = -k x` of the rate `k` of a lognormal draw, its start `x0` of a truncated
/// normal one, and the parameters `a`, `b` of a uniform and an exponential draw.
fn sbml() -> String {
    let assignments: String = [
        ("k", draw("lognormal", &["0", "0.5"])),
        ("x", draw("normal", &["1", "0.2", "0.5", "1.5"])),
        ("a", draw("uniform", &["2", "4"])),
        ("b", draw("exponential", &["2"])),
    ]
    .iter()
    .map(|(id, math)| {
        format!(
            r#"<initialAssignment symbol="{id}"><math {MATH}>{math}</math></initialAssignment>"#
        )
    })
    .collect();
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfParameters><parameter id="k" value="0" constant="true"/><parameter id="a" value="0" constant="true"/><parameter id="b" value="0" constant="true"/><parameter id="x" value="1" constant="false"/></listOfParameters>
<listOfInitialAssignments>{assignments}</listOfInitialAssignments>
<listOfRules><rateRule variable="x"><math {MATH}><apply><times/><apply><minus/><ci>k</ci></apply><ci>x</ci></apply></math></rateRule></listOfRules>
</model></sbml>"#
    )
}

fn request(seed: u64) -> SimulationRequest {
    let selections = ["time", "x", "k", "a", "b"];
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 2.0,
        output: Output::Uniform { steps: 4 },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: selections.iter().map(|s| s.to_string()).collect(),
        settings: IntegratorSettings {
            relative_tolerance: 1e-12,
            absolute_tolerance: Tolerance::Scalar(1e-14),
            ..IntegratorSettings::default()
        },
        seed: Some(seed),
    }
}

#[test]
fn the_c_target_draws_as_the_engine() {
    let sbml = sbml();
    let source = generate(&sbml).unwrap();
    assert_eq!(source.description.draws, ["k__0", "x__0", "a__0", "b__0"]);
    let model = CModel::new(Library::build(&source.code).unwrap(), &source.description).unwrap();
    let mut engine = Engine::new(Box::new(model), source.description.clone()).unwrap();
    let options = CompileOptions {
        parameter_jacobian: false,
        ..CompileOptions::default()
    };
    let compiled = compile(&sbml, &options).unwrap();
    let mut instance = runtime()
        .instantiate(&compiled.wasm, &compiled.description)
        .unwrap();
    let c = engine.simulate(&request(7)).unwrap();
    let w = instance.simulate(&request(7)).unwrap();
    assert_eq!(c.columns, w.columns);
    let width = c.columns.len();
    // the uniform numbers are the ones of the engine (the uniform draw of the arithmetic of
    // IEEE alone has their bits), the other draws agree to the bits of `<math.h>`
    let uniform = 2.0 + 2.0 * draw_unit(7, "a__0");
    assert_eq!(c.values[3].to_bits(), uniform.to_bits());
    assert_eq!(w.values[3].to_bits(), uniform.to_bits());
    for (k, (a, b)) in c.values.iter().zip(&w.values).enumerate() {
        assert!(
            (a - b).abs() <= 1e-12 * b.abs(),
            "{} at row {}: C {a}, wasm {b}",
            c.columns[k % width],
            k / width
        );
    }
    // another seed draws others
    let other = engine.simulate(&request(8)).unwrap();
    assert_ne!(other.values[width + 2], c.values[width + 2]);
}

#[test]
fn the_cuda_target_refuses_draws() {
    let error = generate_cuda(&sbml(), &[]).unwrap_err();
    assert!(matches!(error, CError::Unsupported { .. }), "{error:?}");
    let message = error.to_string();
    assert!(
        message.contains("k__0") && message.contains("#377"),
        "{message}"
    );
}

#[test]
fn the_qfunction_target_refuses_draws() {
    let error = generate_qfunction(&sbml()).unwrap_err();
    assert!(matches!(error, CError::Unsupported { .. }), "{error:?}");
    let message = error.to_string();
    assert!(
        message.contains("k__0") && message.contains("distrib"),
        "{message}"
    );
}
