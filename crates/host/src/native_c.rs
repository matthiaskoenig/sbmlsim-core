//! Native model functions, compiled in the process by the JIT of `sbmlsim-c` (Cranelift) or
//! from the C of the C target with the C compiler of the machine, for the native engine.
//!
//! A [`NativeRuntime`] compiles a model with its [`NativeBackend`]:
//!
//! - [`NativeBackend::Jit`], the default: the JIT, in milliseconds (half a second for a model of
//!   hundreds of states) and without a C compiler.
//!   A model the JIT does not compile (one which reads its history) and a host where it fails
//!   take the C target instead ([`LoadedModel::native_fallback`] says why).
//! - [`NativeBackend::C`]: the C target, a library cached across processes.
//! - [`NativeBackend::Tiered`]: the JIT at once, and the library of the C target compiled on a
//!   thread of its own, which every instance of the model takes from its next call on. Both
//!   compute the same bits, so a simulation which runs while the library arrives gives the
//!   result of either. A model whose library fails keeps the JIT
//!   ([`LoadedModel::wait_for_native_c`] gives the error).
//!
//! The JIT and the C target compute the same bits and the same counters for every model
//! (`crates/c/tests/jit.rs`), so the backend changes the time to load a model and the time of a
//! call, never a result.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use anyhow::Context;
use sbmlsim_abi::{JacobianChoice, ModelSizes};
use sbmlsim_c::{BuildOptions, CError, CModel, CSource, Library};
use sbmlsim_engine::{EngineError, ModelFns};
use sha2::{Digest, Sha256};

use crate::{LoadedModel, MAX_MEMORY_BYTES, ModelCode, ModuleCache};

/// The code of the functions of the models of a [`NativeRuntime`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NativeBackend {
    /// The JIT of `sbmlsim-c`; the C target for a model the JIT does not compile.
    #[default]
    Jit,
    /// The library of the C target, compiled with the C compiler of the machine.
    C,
    /// The JIT at once, the library of the C target from when it is compiled.
    Tiered,
}

impl NativeBackend {
    /// Every backend.
    pub const ALL: [NativeBackend; 3] =
        [NativeBackend::Jit, NativeBackend::C, NativeBackend::Tiered];

    /// The name of the backend: `native-jit`, `native-c` or `native-tiered`.
    pub fn name(self) -> &'static str {
        match self {
            NativeBackend::Jit => "native-jit",
            NativeBackend::C => "native-c",
            NativeBackend::Tiered => "native-tiered",
        }
    }

    /// The backend of a [`NativeBackend::name`].
    pub fn from_name(name: &str) -> Option<NativeBackend> {
        Self::ALL.into_iter().find(|b| b.name() == name)
    }
}

impl std::fmt::Display for NativeBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// A runtime that compiles SBML into native model functions and calls them in the native
/// engine. It does not initialize Wasmtime or accept WebAssembly modules.
pub struct NativeRuntime {
    timeout: Option<std::time::Duration>,
    options: BuildOptions,
    max_memory: usize,
    private_cache: Option<Arc<tempfile::TempDir>>,
    backend: NativeBackend,
}

/// The generated source and loaded native library used for this model.
#[derive(Debug, Clone, serde::Serialize)]
pub struct NativeCProvenance {
    /// SHA-256 of the generated C source.
    pub source_sha256: String,
    /// SHA-256 of the compiled library.
    pub library_sha256: String,
    /// Location of the library loaded by the process.
    pub library_path: PathBuf,
    /// Compiler command and its version.
    pub compiler: String,
    /// Flags used to compile and link the library.
    pub compiler_flags: &'static [&'static str],
}

/// The library of the C target which a tiered model takes when it is compiled.
pub(crate) struct Tier {
    /// The model of the library, once compiled.
    model: OnceLock<CModel>,
    provenance: OnceLock<NativeCProvenance>,
    /// The end of the compilation: `None` while it runs, else its error, if any.
    done: Mutex<Option<Result<(), String>>>,
    finished: Condvar,
}

impl Tier {
    fn finish(&self, result: Result<(), String>) {
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        self.finished.notify_all();
    }
}

/// The functions of a native model as the engine calls them: one model, or the JIT until the
/// library of the C target of a tiered model is compiled.
#[derive(Clone)]
pub(crate) enum NativeCode {
    Single(CModel),
    Tiered { jit: CModel, c: Arc<Tier> },
}

impl NativeCode {
    /// The model which runs a call now.
    fn current(&self) -> &CModel {
        match self {
            NativeCode::Single(model) => model,
            NativeCode::Tiered { jit, c } => c.model.get().unwrap_or(jit),
        }
    }
}

impl ModelFns for NativeCode {
    fn roots_independent_of_algebraic(&self) -> bool {
        self.current().roots_independent_of_algebraic()
    }
    fn begin_parameters(&self, p: &[f64]) {
        self.current().begin_parameters(p)
    }
    fn end_parameters(&self) {
        self.current().end_parameters()
    }
    fn parameters_changed(&self) {
        self.current().parameters_changed()
    }
    fn check_error(&self) -> Result<(), EngineError> {
        self.current().check_error()
    }
    fn defaults(&self, p: &mut [f64], y: &mut [f64]) {
        self.current().defaults(p, y)
    }
    fn init(&self, t: f64, p: &mut [f64], y: &mut [f64], fixed: &[u8]) {
        self.current().init(t, p, y, fixed)
    }
    fn rhs(&self, t: f64, y: &[f64], p: &[f64], ydot: &mut [f64]) {
        self.current().rhs(t, y, p, ydot)
    }
    fn jac(&self, t: f64, y: &[f64], p: &[f64], values: &mut [f64]) {
        self.current().jac(t, y, p, values)
    }
    fn jac_p(&self, at: usize, t: f64, y: &[f64], p: &[f64], values: &mut [f64]) -> bool {
        self.current().jac_p(at, t, y, p, values)
    }
    fn sparse_kernel(&self) -> Option<sbmlsim_csolvers::sparse::Kernel> {
        // the kernels of the JIT and of the library compute the same bits, and both stay loaded
        // as long as the model
        self.current().sparse_kernel()
    }
    fn roots(&self, t: f64, y: &[f64], p: &[f64], g: &mut [f64]) {
        self.current().roots(t, y, p, g)
    }
    fn trigger(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> bool {
        self.current().trigger(i, t, y, p)
    }
    fn priority(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        self.current().priority(i, t, y, p)
    }
    fn delay(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        self.current().delay(i, t, y, p)
    }
    fn propensity(&self, j: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        self.current().propensity(j, t, y, p)
    }
    fn event_values(&self, i: u32, t: f64, y: &[f64], p: &[f64], out: &mut [f64]) {
        self.current().event_values(i, t, y, p, out)
    }
    fn event_apply(&self, i: u32, t: f64, values: &[f64], y: &mut [f64], p: &mut [f64]) {
        self.current().event_apply(i, t, values, y, p)
    }
    fn selections(&self, t: f64, y: &[f64], p: &[f64], mask: &[u8], out: &mut [f64]) {
        self.current().selections(t, y, p, mask, out)
    }
    fn selection_batch_capacity(&self) -> usize {
        self.current().selection_batch_capacity()
    }
    fn selections_batch(
        &self,
        times: &[f64],
        states: &[f64],
        p: &[f64],
        mask: &[u8],
        out: &mut [f64],
    ) {
        self.current().selections_batch(times, states, p, mask, out)
    }
    fn assign(&self, t: f64, y: &mut [f64], p: &mut [f64]) {
        self.current().assign(t, y, p)
    }
    fn sizes(&self) -> ModelSizes {
        self.current().sizes()
    }
    fn set_history(
        &self,
        data: &[u8],
        updates: &[(usize, usize)],
        address: usize,
    ) -> Result<u32, EngineError> {
        self.current().set_history(data, updates, address)
    }
    fn read_history_status(&self, data: &mut [u8]) -> Result<bool, EngineError> {
        self.current().read_history_status(data)
    }
    fn read_history_queries(&self, at: usize, out: &mut [f64]) -> Result<bool, EngineError> {
        self.current().read_history_queries(at, out)
    }
}

/// The compiled functions of a model of a [`NativeRuntime`].
pub(crate) struct CompiledNative {
    pub(crate) equations: Option<Arc<sbmlsim_ir::Model>>,
    pub(crate) timeout: Option<std::time::Duration>,
    pub(crate) model: NativeCode,
    /// The backend of the runtime which loaded the model.
    backend: NativeBackend,
    /// The library of a model of the C target.
    provenance: Option<NativeCProvenance>,
    /// Why a model of the JIT runs the code of the C target.
    fallback: Option<String>,
    // Preserve temporary files while the loaded model can supply new instances.
    pub(crate) private_cache: Option<Arc<tempfile::TempDir>>,
}

impl CompiledNative {
    /// The name of the backend which loaded the model.
    pub(crate) fn backend_name(&self) -> &'static str {
        self.backend.name()
    }
}

impl NativeRuntime {
    /// Configure the result memory bound and the compiled library cache, with the backend
    /// [`NativeBackend::Jit`] ([`NativeRuntime::with_backend`]). Disabled persistent caching
    /// creates a private temporary directory.
    pub fn new(max_memory_bytes: Option<usize>, cache: ModuleCache) -> anyhow::Result<Self> {
        let (mut options, mut private_cache) = match cache {
            ModuleCache::Default => (BuildOptions::from_env()?, None),
            ModuleCache::Directory(dir) => (BuildOptions::with_cache_directory(dir), None),
            ModuleCache::Disabled => {
                let tmp = Arc::new(tempfile::TempDir::new()?);
                (
                    BuildOptions::with_cache_directory(tmp.path().to_owned()),
                    Some(tmp),
                )
            }
        };
        options.cache_dir = std::path::absolute(options.cache_dir)?;
        if private_cache.is_none()
            && std::fs::create_dir_all(&options.cache_dir)
                .and_then(|()| tempfile::tempfile_in(&options.cache_dir))
                .is_err()
        {
            let temporary = Arc::new(tempfile::TempDir::new()?);
            options.cache_dir = temporary.path().to_owned();
            private_cache = Some(temporary);
        }
        Ok(Self {
            timeout: None,
            options,
            max_memory: max_memory_bytes.unwrap_or(MAX_MEMORY_BYTES),
            private_cache,
            backend: NativeBackend::default(),
        })
    }

    /// Set a fresh wall-clock deadline for each simulation or stepper operation.
    pub fn with_execution_timeout(mut self, timeout: Option<std::time::Duration>) -> Self {
        self.timeout = timeout.filter(|limit| !limit.is_zero());
        self
    }

    /// The code of the functions of the models this runtime loads.
    pub fn with_backend(mut self, backend: NativeBackend) -> Self {
        self.backend = backend;
        self
    }

    /// The backend of the models this runtime loads.
    pub fn backend(&self) -> NativeBackend {
        self.backend
    }

    /// The persistent native library directory, or none for private temporary builds.
    pub fn cache_directory(&self) -> Option<&Path> {
        self.private_cache
            .is_none()
            .then_some(&self.options.cache_dir)
    }

    /// Compile SBML with the backend of the runtime and load its model. A model which neither
    /// the JIT nor the C target supports is an error.
    pub fn load_sbml(&self, sbml: &str, driven: &[String]) -> anyhow::Result<LoadedModel> {
        self.load_sbml_with_parameter_jacobian(sbml, driven, false)
    }

    /// Load SBML, optionally generating analytic parameter derivatives for forward sensitivities.
    pub fn load_sbml_with_parameter_jacobian(
        &self,
        sbml: &str,
        driven: &[String],
        parameter_jacobian: bool,
    ) -> anyhow::Result<LoadedModel> {
        let doc = sbmlsim_sbml::read(sbml).map_err(|e| CError::Model(e.to_string()))?;
        self.load_document_with_parameter_jacobian(&doc, driven, parameter_jacobian)
    }

    /// Compile a parsed (possibly modified) SBML document with the backend of the runtime.
    pub fn load_document(
        &self,
        document: &sbmlsim_sbml::Document,
        driven: &[String],
    ) -> anyhow::Result<LoadedModel> {
        self.load_document_with_parameter_jacobian(document, driven, false)
    }

    /// Load an edited document with the same optional parameter derivative policy as SBML text.
    pub fn load_document_with_parameter_jacobian(
        &self,
        document: &sbmlsim_sbml::Document,
        driven: &[String],
        parameter_jacobian: bool,
    ) -> anyhow::Result<LoadedModel> {
        let model = sbmlsim_c::document_model(document, driven)?;
        let c = move |model: &sbmlsim_ir::Model| {
            sbmlsim_c::generate_model_with_options(
                model,
                true,
                JacobianChoice::Auto,
                parameter_jacobian,
            )
        };
        self.load_model(model, true, JacobianChoice::Auto, parameter_jacobian, c)
    }

    /// Load a model compiled with `options` from `document`, whose C target `source` is
    /// generated already, with the backend of the runtime: the JIT compiles the document
    /// with the same options, and `source` is the library of the C target, for
    /// [`NativeBackend::C`], [`NativeBackend::Tiered`] and a model the JIT does not compile.
    /// `source` must be the C of `document` and `options`.
    pub fn load_compiled(
        &self,
        document: &sbmlsim_sbml::Document,
        options: &sbmlsim_compiler::CompileOptions,
        source: &CSource,
    ) -> anyhow::Result<LoadedModel> {
        if self.backend == NativeBackend::C {
            return self.load_generated(source);
        }
        let model = sbmlsim_c::document_model(document, &options.driven)?;
        let source = source.clone();
        self.load_model(
            model,
            options.optimize,
            options.jacobian,
            options.parameter_jacobian,
            move |_: &sbmlsim_ir::Model| Ok(source),
        )
    }

    /// Load `model` with the backend of the runtime, whose C target `c` gives.
    fn load_model(
        &self,
        model: sbmlsim_ir::Model,
        optimize: bool,
        jacobian: JacobianChoice,
        parameter_jacobian: bool,
        c: impl FnOnce(&sbmlsim_ir::Model) -> Result<CSource, CError> + Send + 'static,
    ) -> anyhow::Result<LoadedModel> {
        if self.backend == NativeBackend::C {
            return self.load_generated(&c(&model)?);
        }
        let jitted =
            match sbmlsim_c::jit_model_with_options(&model, optimize, jacobian, parameter_jacobian)
            {
                Ok(jitted) => jitted,
                Err(error @ (CError::JitUnsupported { .. } | CError::Jit(_))) => {
                    return self.load_c(&c(&model)?, self.backend, Some(error.to_string()));
                }
                Err(error) => return Err(error.into()),
            };
        let model = Arc::new(model);
        let equations = (self.timeout.is_none()
            && jitted.description.n_delays == 0
            && !model.rate_rules.is_empty())
        .then(|| model.clone());
        let code = match self.backend {
            NativeBackend::Tiered => {
                let tier = Arc::new(Tier {
                    model: OnceLock::new(),
                    provenance: OnceLock::new(),
                    done: Mutex::new(None),
                    finished: Condvar::new(),
                });
                let (thread_tier, options) = (tier.clone(), self.options.clone());
                // the temporary directory of the library outlives its compilation
                let cache = self.private_cache.clone();
                let spawned = std::thread::Builder::new()
                    .name("sbmlsim-native-c".into())
                    .spawn(move || {
                        let _cache = cache;
                        let result = c(&model)
                            .map_err(anyhow::Error::from)
                            .and_then(|source| {
                                let (library, provenance) = build(&options, &source)?;
                                let compiled = CModel::new(library, &source.description)?;
                                // the provenance first: the model is what readers wait for
                                let _ = thread_tier.provenance.set(provenance);
                                let _ = thread_tier.model.set(compiled);
                                Ok(())
                            })
                            .map_err(|e| format!("{e:#}"));
                        thread_tier.finish(result);
                    });
                if let Err(error) = spawned {
                    tier.finish(Err(format!("the compilation does not start: {error}")));
                }
                NativeCode::Tiered {
                    jit: jitted.model,
                    c: tier,
                }
            }
            _ => NativeCode::Single(jitted.model),
        };
        Ok(self.loaded(
            jitted.description,
            code,
            self.backend,
            None,
            None,
            equations,
        ))
    }

    /// Build or reuse the native library for already generated C (the backend
    /// [`NativeBackend::C`] whatever the backend of the runtime).
    pub fn load_generated(&self, source: &CSource) -> anyhow::Result<LoadedModel> {
        self.load_c(source, NativeBackend::C, None)
    }

    /// The model of the library of `source`, loaded by `backend`, for the reason `fallback`
    /// when the JIT failed.
    fn load_c(
        &self,
        source: &CSource,
        backend: NativeBackend,
        fallback: Option<String>,
    ) -> anyhow::Result<LoadedModel> {
        let (library, provenance) = build(&self.options, source)?;
        let model = CModel::new(library, &source.description)?;
        Ok(self.loaded(
            source.description.clone(),
            NativeCode::Single(model),
            backend,
            Some(provenance),
            fallback,
            None,
        ))
    }

    fn loaded(
        &self,
        description: sbmlsim_abi::ModelDescription,
        model: NativeCode,
        backend: NativeBackend,
        provenance: Option<NativeCProvenance>,
        fallback: Option<String>,
        equations: Option<Arc<sbmlsim_ir::Model>>,
    ) -> LoadedModel {
        LoadedModel {
            desc: Arc::new(description),
            identity: Arc::new(()),
            max_memory: self.max_memory,
            code: ModelCode::Native(Box::new(CompiledNative {
                timeout: self.timeout,
                equations,
                model,
                backend,
                provenance,
                fallback,
                private_cache: self.private_cache.clone(),
            })),
        }
    }
}

/// The lowercase hexadecimal digits of a digest.
fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The library of `source` (built or from the cache) and its provenance.
fn build(
    options: &BuildOptions,
    source: &CSource,
) -> anyhow::Result<(Arc<Library>, NativeCProvenance)> {
    let library = Library::build_with(&source.code, options)?;
    let path = library.path().to_path_buf();
    let file = std::fs::File::open(&path)
        .with_context(|| format!("opening native model library {}", path.display()))?;
    // sha2 0.11 hashes no `std::io::Write`: the library is hashed one buffer of the reader at
    // a time instead of read whole
    let mut reader = std::io::BufReader::new(file);
    let mut digest = Sha256::new();
    loop {
        let chunk = reader
            .fill_buf()
            .with_context(|| format!("hashing native model library {}", path.display()))?;
        if chunk.is_empty() {
            break;
        }
        digest.update(chunk);
        let read = chunk.len();
        reader.consume(read);
    }
    let provenance = NativeCProvenance {
        source_sha256: hex(&Sha256::digest(source.code.as_bytes())),
        library_sha256: hex(&digest.finalize()),
        library_path: path,
        compiler: format!("{}: {}", options.compiler, options.compiler_version()?),
        compiler_flags: &sbmlsim_c::FLAGS,
    };
    Ok((library, provenance))
}

impl LoadedModel {
    fn native(&self) -> Option<&CompiledNative> {
        match &self.code {
            ModelCode::Native(code) => Some(code),
            #[cfg(feature = "wasm-runtime")]
            ModelCode::Wasm(_) => None,
        }
    }

    /// The compiler and library of a model whose functions are those of the C target: one of
    /// [`NativeBackend::C`], one the JIT does not compile, and a tiered model once its library
    /// is compiled.
    pub fn native_c_provenance(&self) -> Option<&NativeCProvenance> {
        let code = self.native()?;
        match &code.model {
            NativeCode::Single(_) => code.provenance.as_ref(),
            NativeCode::Tiered { c, .. } => c.provenance.get(),
        }
    }

    /// The code which runs the functions of a native model now: `jit` or `c`.
    pub fn native_code(&self) -> Option<&'static str> {
        Some(if self.native()?.model.current().is_jit() {
            "jit"
        } else {
            "c"
        })
    }

    /// Why a model of [`NativeBackend::Jit`] or [`NativeBackend::Tiered`] runs the code of the
    /// C target: the error of the JIT.
    pub fn native_fallback(&self) -> Option<&str> {
        self.native()?.fallback.as_deref()
    }

    /// Waits until the library of the C target of a tiered model is compiled and taken; the
    /// error of its compilation, after which the model keeps the JIT. Returns at once for a
    /// model of another backend.
    pub fn wait_for_native_c(&self) -> Result<(), String> {
        let Some(CompiledNative {
            model: NativeCode::Tiered { c, .. },
            ..
        }) = self.native()
        else {
            return Ok(());
        };
        let mut done = c.done.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(result) = done.as_ref() {
                return result.clone();
            }
            done = c.finished.wait(done).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// The backend of the runtime which loaded a native model ([`NativeBackend::C`] for one of
    /// [`NativeRuntime::load_generated`]).
    pub fn native_backend(&self) -> Option<NativeBackend> {
        Some(self.native()?.backend)
    }
}
