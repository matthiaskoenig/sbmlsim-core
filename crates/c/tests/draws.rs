//! The draws of distrib in the targets of C: the C target runs inside the engine, which fills
//! the parameters of the draws as for `model.wasm`, so it draws the same numbers; the CUDA
//! target initializes one stream per point. The QFunction refuses draws.

mod common;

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
fn cuda_draws_once_per_point_and_resumes_with_the_same_parameters() {
    use common::{CudaPoints, cuda_host_library};
    use sbmlsim_abi::draws::child_seed;
    let source = generate_cuda(&sbml(), &[]).unwrap();
    let library = cuda_host_library::<f64>(&source);
    let n = 5;
    let mut points = CudaPoints::<f64>::new(
        &source,
        &vec![0.0; n],
        &vec![0.0; source.parameter_ids.len() * n],
    );
    let u = source.draw_inputs(7, n);
    assert_ne!(u[0], u[1]);
    type Init = unsafe extern "C" fn(i64, f64, *mut f64, *mut f64, *const f64);
    // SAFETY: this is the signature of the generated double initializer.
    // The points own n rows in each state, parameter and draw column.
    unsafe {
        let init: Init = library
            .symbol(source.initializer.as_ref().unwrap())
            .unwrap();
        init(
            n as i64,
            0.0,
            points.y.as_mut_ptr(),
            points.p.as_mut_ptr(),
            u.as_ptr(),
        );
    }
    let c = generate(&sbml()).unwrap();
    let model = CModel::new(Library::build(&c.code).unwrap(), &c.description).unwrap();
    let mut engine = Engine::new(Box::new(model), c.description).unwrap();
    let mut expected = Vec::new();
    for i in 0..n {
        let seed = child_seed(7, i as u64);
        for (k, id) in source.description.draws.iter().enumerate() {
            assert_eq!(u[k * n + i].to_bits(), draw_unit(seed, id).to_bits());
        }
        let out = engine.simulate(&request(seed)).unwrap();
        assert!((points.y[i] - out.values[1]).abs() < 1e-13);
        for (j, id) in ["k", "a", "b"].iter().enumerate() {
            let k = source
                .parameter_ids
                .iter()
                .position(|name| name == id)
                .unwrap();
            assert!((points.p[k * n + i] - out.values[j + 2]).abs() < 1e-13);
        }
        expected.push(out.values[21]);
    }
    for start in [0.0, 1.0] {
        points.advance(
            &library,
            &source,
            (start, start + 1.0),
            (1e-9, 1e-12),
            100000,
        );
        assert_eq!(points.status, vec![0; n]);
    }
    for (x, y) in points.y.iter().zip(expected) {
        assert!((x - y).abs() < 1e-7, "{x} vs {y}");
    }
    cuda_host_library::<f32>(&source);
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
