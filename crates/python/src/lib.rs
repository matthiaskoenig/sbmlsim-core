//! The python bindings of sbmlsim-core: the extension module `sbmlsim_core._core`, which the
//! package `sbmlsim_core` re-exports.

/// The allocator of the extension module on every target but macOS.
///
/// Historical Wasmtime-host compile and memory measurements for the allocator are in
/// `bench/RESULTS.md` ("CPU features, the instruction set and the allocator").
/// The Python native-C path has different allocations. The dependency selects mimalloc v2:
/// the bundled v3.3.2 loses its main heap when the thread which first imported this extension
/// exits (microsoft/mimalloc#1287). A later Rayon worker faults in `_mi_subproc`.
///
/// It is set here and not in a crate which is also an rlib, so that it takes the choice away
/// from no rust caller: a rust program links `sbmlsim-host` and `sbmlsim-compiler` instead.
///
/// On macOS it is not a choice this wheel is allowed to make, and the macOS wheel links no
/// mimalloc at all. mimalloc keeps the heap of a thread in a thread local, and on macOS, where a
/// first access to a `__thread` variable can call `malloc` and recurse into the allocator, it
/// does not use one: it claims two slots of the pthread TLS block by compiled in number (108 and
/// 109 in mimalloc v3, which is what `mimalloc 0.1` builds unless asked for v2, which claimed
/// 89) and reads them with inline assembly off `tpidrro_el0`. The slots are process wide and the
/// numbers are baked into the artifact, so two extension modules which each link a copy of
/// mimalloc own the same two: every allocation of the one reads the heap the other left in the
/// slot, takes blocks out of the free lists of pages owned by a heap of the other instance
/// without a lock, because the heap of a thread needs none, and frees blocks through a page map
/// which never saw the arena they came from. What follows is heap corruption, and its symptom is
/// anything at all: an impossible value, a dependency panicking on a state it cannot reach, a
/// SIGBUS while a backtrace is symbolized. mimalloc's own header says it of the model it picks
/// there, "This goes wrong though if the OS or a library uses the same fixed slot".
///
/// This was observed and not deduced, next to this very wheel. `pkpdutils-core` linked the same
/// mimalloc as its own `#[global_allocator]`, and the test suite of `sbmlsim`, which imports
/// both extensions into one interpreter, failed on macOS and only on macOS (sbmlsim#565): 25
/// failures and 26 errors with both modules loaded, a clean run of the same commit with the
/// other module held back, and clean runs on linux x86_64, linux aarch64 and windows with both.
/// That module fixed it on its side first (pkpdutils-core#11), which took the collision out of
/// that pair; the hazard is a property of this wheel, not of the pair, since any third extension
/// which links mimalloc v3 brings it back and a wheel cannot know what else an interpreter will
/// load. The two slot numbers are not reserved either: mimalloc moved from 89 to 108 and 109
/// between v2 and v3 because 89 "seems used now", so pinning the other major version would only
/// move the collision to whatever pins that one. On macOS the system allocator it is (#40).
///
/// Every other platform keeps mimalloc, because no other platform has the collision: the ELF
/// targets give each shared object its own initial-exec TLS block and windows allocates a slot
/// per instance with `TlsAlloc`. What macOS gives up is not measured: the figures above are
/// against glibc malloc on linux, and macOS allocates through libmalloc, which is another design
/// with its own per thread caches, so they are no estimate of what the gate costs there.
///
/// `sbmlsim_core.__allocator__` reports which of the two a build is, so that the question is
/// answered by the artifact and not by this comment.
#[cfg(not(target_os = "macos"))]
mod allocator {
    /// The value of `__allocator__` of the module.
    pub const NAME: &str = "mimalloc";

    #[global_allocator]
    static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
}

/// The allocator of the extension module on macOS: the system one, for the reason above.
#[cfg(target_os = "macos")]
mod allocator {
    /// The value of `__allocator__` of the module.
    pub const NAME: &str = "system";
}

mod analysis_math;
mod augment;
#[cfg(feature = "burn")]
mod burn;
mod chaos;
mod compile;
mod errors;
mod fit;
mod fitplots;
mod fitproblem;
mod info;
mod network_edit;
mod ode;
mod petab;
mod plot;
mod priors;
mod runtime;
mod sampling;
mod scan;
mod sciml;
mod sensitivity;
mod simulate;
mod stats;
mod stepper;
mod thin;
mod uncertainty;
mod units;

use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};
use sbmlsim_abi::{MODEL_CONTRACT, SIMULATION_CONTRACT};

use compile::{CompiledModel, compile_sbml};
use errors::{
    CompileError, IntegrationError, InternalError, LoadError, PointError, RequestError,
    SbmlsimCoreError, ScanError, SimulationError, UnitError, UnsupportedError,
};
use runtime::{LoadedModel, Runtime};
use simulate::{Instance, OutputLocalErrors, OutputSensitivities, SimulationOutput};

/// The extension module of the package `sbmlsim_core`.
#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // rust-numpy imports the array API of numpy at the first array it builds, and an interrupt
    // pending then would abort that import as a panic; build one here, where none of ours can
    // be pending, so a Ctrl-C during the first batch is a KeyboardInterrupt
    drop(numpy::PyArray1::<f64>::zeros(m.py(), 0, false));
    m.add("REPLAY_RATE_RULES", true)?;
    m.add("MODEL_CONTRACT", MODEL_CONTRACT)?;
    m.add("SIMULATION_CONTRACT", SIMULATION_CONTRACT)?;
    m.add("FIT_CONTRACT", sbmlsim_fit::FIT_CONTRACT)?;
    m.add("FIT_CONVERGED", sbmlsim_fit::CONVERGED.to_vec())?;
    m.add("FIT_METHODS", fit_methods(m.py())?)?;
    m.add("FIT_FAILED_RUN", sbmlsim_fit::FAILED_RUN)?;
    m.add("FIGURE_CONTRACT", sbmlsim_plot::FIGURE_CONTRACT)?;
    m.add("COLOR_SCALES", sbmlsim_plot::COLOR_SCALES.to_vec())?;
    m.add("FIT_PLOTS", sbmlsim_fitplots::PLOTS.to_vec())?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    // the allocator this build routes its allocations through, which is not the same on
    // every platform: see `mod allocator`
    m.add("__allocator__", allocator::NAME)?;
    m.add("THIRD_PARTY", sbmlsim_host::THIRD_PARTY_NOTICES)?;
    m.add("SbmlsimCoreError", m.py().get_type::<SbmlsimCoreError>())?;
    m.add("CompileError", m.py().get_type::<CompileError>())?;
    m.add("LoadError", m.py().get_type::<LoadError>())?;
    m.add("SimulationError", m.py().get_type::<SimulationError>())?;
    m.add("RequestError", m.py().get_type::<RequestError>())?;
    m.add("IntegrationError", m.py().get_type::<IntegrationError>())?;
    m.add("UnsupportedError", m.py().get_type::<UnsupportedError>())?;
    m.add("InternalError", m.py().get_type::<InternalError>())?;
    m.add("UnitError", m.py().get_type::<UnitError>())?;
    m.add("ScanError", m.py().get_type::<ScanError>())?;
    m.add("SCAN_CONTRACT", sbmlsim_scan::SCAN_CONTRACT)?;
    m.add("SCAN_RESULT_CONTRACT", sbmlsim_scan::RESULT_CONTRACT)?;
    m.add("PLAN_CONTRACT", sbmlsim_scan::PLAN_CONTRACT)?;
    m.add(
        "FITPROBLEM_CONTRACT",
        sbmlsim_fitproblem::FITPROBLEM_CONTRACT,
    )?;
    m.add(
        "FitProblemError",
        m.py().get_type::<errors::FitProblemError>(),
    )?;
    m.add_class::<fitproblem::FitModelPy>()?;
    m.add_function(wrap_pyfunction!(fitproblem::fitproblem_build, m)?)?;
    m.add_function(wrap_pyfunction!(fitproblem::fitproblem_analyses, m)?)?;
    m.add_function(wrap_pyfunction!(fitproblem::fitproblem_plans, m)?)?;
    m.add_function(wrap_pyfunction!(fitproblem::fitproblem_starts, m)?)?;
    m.add_function(wrap_pyfunction!(fitproblem::fitproblem_check_options, m)?)?;
    m.add_class::<fitproblem::DocumentProblemPy>()?;
    m.add_function(wrap_pyfunction!(
        fitproblem::fitproblem_document_problem,
        m
    )?)?;
    m.add_class::<scan::EquilibrationBatch>()?;
    m.add_class::<scan::ScanPlanner>()?;
    m.add_function(wrap_pyfunction!(scan::compile_plans, m)?)?;
    m.add("REFERENCES_CONTRACT", sbmlsim_scan::REFERENCES_CONTRACT)?;
    m.add_function(wrap_pyfunction!(scan::scan_references_request, m)?)?;
    m.add_function(wrap_pyfunction!(scan::scan_reference_matrix, m)?)?;
    m.add_function(wrap_pyfunction!(scan::scan_references_of, m)?)?;
    #[cfg(feature = "burn")]
    m.add_class::<burn::BurnNetwork>()?;
    #[cfg(feature = "burn")]
    m.add_class::<burn::BurnObjective>()?;
    m.add_class::<CompiledModel>()?;
    m.add_class::<Runtime>()?;
    m.add_class::<LoadedModel>()?;
    m.add_class::<fit::FitProblem>()?;
    m.add_class::<simulate::BatchExecutor>()?;
    m.add_class::<simulate::PreparedSimulation>()?;
    m.add_class::<Instance>()?;
    m.add_class::<stepper::Stepper>()?;
    m.add_class::<stepper::AdvanceResult>()?;
    m.add_class::<PointError>()?;
    m.add_class::<SimulationOutput>()?;
    m.add_class::<OutputSensitivities>()?;
    m.add_class::<OutputLocalErrors>()?;
    m.add_function(wrap_pyfunction!(runtime::fit_models, m)?)?;
    m.add_function(wrap_pyfunction!(runtime::fit_problem_of_models, m)?)?;
    m.add_class::<petab::PetabProblemPy>()?;
    m.add_function(wrap_pyfunction!(petab::petab_manifest, m)?)?;
    m.add_function(wrap_pyfunction!(petab::petab_rows, m)?)?;
    m.add_function(wrap_pyfunction!(petab::petab_render, m)?)?;
    m.add_function(wrap_pyfunction!(petab::petab_formula_mathml, m)?)?;
    m.add_class::<units::UnitRegistry>()?;
    m.add("ODE_CONTRACT", sbmlsim_ode::ODE_CONTRACT)?;
    m.add_class::<ode::EquationSystem>()?;
    m.add_function(wrap_pyfunction!(compile_sbml, m)?)?;
    m.add_function(wrap_pyfunction!(sciml::sciml_predict, m)?)?;
    m.add_function(wrap_pyfunction!(sciml::sciml_nominal, m)?)?;
    m.add_function(wrap_pyfunction!(sciml::sciml_layer, m)?)?;
    let sbml = PyModule::new(m.py(), "sbml")?;
    sbmlutils_core::python::register(&sbml)?;
    network_edit::register(&sbml)?;
    augment::register(&sbml)?;
    sbml.add_function(wrap_pyfunction!(info::drive, &sbml)?)?;
    sbml.add_function(wrap_pyfunction!(info::clamp, &sbml)?)?;
    sbml.add_function(wrap_pyfunction!(info::selection_math, &sbml)?)?;
    m.add_submodule(&sbml)?;
    m.add_function(wrap_pyfunction!(info::validate_sbml, m)?)?;
    m.add_function(wrap_pyfunction!(info::model_info, m)?)?;
    m.add_function(wrap_pyfunction!(info::flatten_comp, m)?)?;
    m.add_function(wrap_pyfunction!(info::with_parameters, m)?)?;
    m.add_function(wrap_pyfunction!(runtime_wasm, m)?)?;
    m.add_function(wrap_pyfunction!(plot_wasm, m)?)?;
    m.add_function(wrap_pyfunction!(chaos::chaos_expansion, m)?)?;
    m.add_function(wrap_pyfunction!(chaos::chaos_design_matrix, m)?)?;
    m.add_function(wrap_pyfunction!(chaos::chaos_predict, m)?)?;
    m.add_function(wrap_pyfunction!(chaos::chaos_fit, m)?)?;
    m.add_function(wrap_pyfunction!(chaos::chaos_supported, m)?)?;
    m.add("CHAOS_MAX_TERMS", sbmlsim_chaos::MAX_TERMS)?;
    m.add("CHAOS_POINTS_PER_TERM", sbmlsim_chaos::POINTS_PER_TERM)?;
    m.add("CHAOS_RANK_TOLERANCE", sbmlsim_chaos::RANK_TOLERANCE)?;
    m.add_function(wrap_pyfunction!(plot::render_svg, m)?)?;
    m.add_function(wrap_pyfunction!(plot::render_png, m)?)?;
    m.add_function(wrap_pyfunction!(plot::figure_geometry, m)?)?;
    m.add_function(wrap_pyfunction!(plot::text_width, m)?)?;
    m.add_function(wrap_pyfunction!(plot::pick, m)?)?;
    m.add_function(wrap_pyfunction!(plot::color_scale, m)?)?;
    m.add_function(wrap_pyfunction!(plot::series_color, m)?)?;
    m.add_function(wrap_pyfunction!(plot::image_png, m)?)?;
    m.add_function(wrap_pyfunction!(fitplots::fitplot, m)?)?;
    m.add_function(wrap_pyfunction!(thin::thin_kept_points, m)?)?;
    // the statistics of the analyses, `sbmlsim_core.stats`
    stats::register(m)?;
    priors::register(m)?;
    analysis_math::register(m)?;
    // the distributions, the grammar of distrib and the domains, `sbmlsim_core.sampling`
    sampling::register(m)?;
    // the propagation of uncertainty and the moments of an uncertain value,
    // `sbmlsim_core.uncertainty`
    uncertainty::register(m)?;
    m.add_function(wrap_pyfunction!(
        sensitivity::sensitivity_sobol_sequence,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(sensitivity::sensitivity_saltelli, m)?)?;
    m.add_function(wrap_pyfunction!(sensitivity::sensitivity_fast_sample, m)?)?;
    m.add_function(wrap_pyfunction!(sensitivity::sensitivity_morris_sample, m)?)?;
    m.add_function(wrap_pyfunction!(sensitivity::sensitivity_sobol_indices, m)?)?;
    m.add_function(wrap_pyfunction!(sensitivity::sensitivity_fast_indices, m)?)?;
    m.add_function(wrap_pyfunction!(
        sensitivity::sensitivity_morris_effects,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(sensitivity::sensitivity_classify, m)?)?;
    m.add_function(wrap_pyfunction!(
        sensitivity::sensitivity_classification_symbols,
        m
    )?)?;
    m.add("SENSITIVITY_CLASSES", sensitivity::classes(m.py())?)?;
    Ok(())
}

/// The bytes of the runtime this extension embeds, `engine.wasm`, `mathlib.wasm` and
/// `compiler.wasm` (the ones of `sbmlsim-core runtime` and of the npm package of the release),
/// by the keys `engine`, `mathlib` and `compiler`: what a page which simulates the models
/// compiled here runs them with, and the compiler it compiles a model of its own with
/// (`js/compile.mjs`).
#[pyfunction]
fn runtime_wasm(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
    let files = PyDict::new(py);
    files.set_item("engine", PyBytes::new(py, sbmlsim_host::ENGINE_WASM))?;
    files.set_item("mathlib", PyBytes::new(py, sbmlsim_host::MATHLIB_WASM))?;
    files.set_item("compiler", PyBytes::new(py, sbmlsim_host::COMPILER_WASM))?;
    Ok(files)
}

/// The bytes of `plot.wasm` this extension embeds (the one of `sbmlsim-core runtime` and of the
/// npm package of the release), the renderer of the figures in a page: the SVG of a `figure/1`
/// spec byte for byte as `render_svg` gives it, its geometry and the pick of a point, through
/// the C ABI of `crates/plot-wasm`.
#[pyfunction]
fn plot_wasm(py: Python<'_>) -> Bound<'_, PyBytes> {
    PyBytes::new(py, sbmlsim_host::PLOT_WASM)
}

/// The optimizers of a fit by their names (`sbmlsim_fit::METHODS`): their `kind`, the fields of
/// the settings they read (`settings`), the fields of their block (`options`), whether they
/// start at the start of a run (`uses_start`) and whether they need finite bounds
/// (`finite_bounds`).
fn fit_methods(py: Python<'_>) -> PyResult<Bound<'_, pyo3::types::PyDict>> {
    let methods = pyo3::types::PyDict::new(py);
    for method in sbmlsim_fit::METHODS {
        let entry = pyo3::types::PyDict::new(py);
        entry.set_item("kind", method.kind)?;
        entry.set_item("settings", method.settings.to_vec())?;
        entry.set_item("options", method.options.to_vec())?;
        entry.set_item("uses_start", method.uses_start)?;
        entry.set_item("finite_bounds", method.finite_bounds)?;
        methods.set_item(method.name, entry)?;
    }
    Ok(methods)
}
