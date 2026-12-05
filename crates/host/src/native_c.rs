//! Native model functions compiled from SBML with the host C compiler.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use sbmlsim_c::{BuildOptions, CModel, CSource, Library};
use sha2::{Digest, Sha256};

use crate::{LoadedModel, MAX_MEMORY_BYTES, ModelCode, ModuleCache};

/// A runtime that generates C from SBML and calls the compiled functions in the
/// native engine. It does not initialize Wasmtime or accept WebAssembly modules.
pub struct NativeCRuntime {
    timeout: Option<std::time::Duration>,
    options: BuildOptions,
    max_memory: usize,
    private_cache: Option<Arc<tempfile::TempDir>>,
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

pub(crate) struct CompiledC {
    pub(crate) timeout: Option<std::time::Duration>,
    pub(crate) model: CModel,
    provenance: NativeCProvenance,
    // Preserve temporary files while the loaded model can supply new instances.
    pub(crate) private_cache: Option<Arc<tempfile::TempDir>>,
}

impl NativeCRuntime {
    /// Configure the result memory bound and the compiled library cache.
    /// Disabled persistent caching creates a private temporary directory.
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
        })
    }

    /// Set a fresh wall-clock deadline for each simulation or stepper operation.
    pub fn with_execution_timeout(mut self, timeout: Option<std::time::Duration>) -> Self {
        self.timeout = timeout.filter(|limit| !limit.is_zero());
        self
    }

    /// The persistent native library directory, or none for private temporary builds.
    pub fn cache_directory(&self) -> Option<&Path> {
        self.private_cache
            .is_none()
            .then_some(&self.options.cache_dir)
    }

    /// Lower SBML to C and load its compiled model. Unsupported models raise an
    /// error from the C target without switching to another execution backend.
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
        let doc = sbmlsim_sbml::read(sbml).map_err(|e| sbmlsim_c::CError::Model(e.to_string()))?;
        self.load_document_with_parameter_jacobian(&doc, driven, parameter_jacobian)
    }

    /// Lower a parsed (possibly modified) SBML document, retaining the native backend.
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
        self.load_generated(&sbmlsim_c::generate_document_with_parameter_jacobian(
            document,
            driven,
            parameter_jacobian,
        )?)
    }

    /// Build or reuse the native library for already generated C.
    pub fn load_generated(&self, source: &CSource) -> anyhow::Result<LoadedModel> {
        let library = Library::build_with(&source.code, &self.options)?;
        let path = library.path().to_path_buf();
        let mut file = std::fs::File::open(&path)
            .with_context(|| format!("opening native model library {}", path.display()))?;
        let mut digest = Sha256::new();
        std::io::copy(&mut file, &mut digest)
            .with_context(|| format!("hashing native model library {}", path.display()))?;
        let provenance = NativeCProvenance {
            source_sha256: format!("{:x}", Sha256::digest(source.code.as_bytes())),
            library_sha256: format!("{:x}", digest.finalize()),
            library_path: path,
            compiler: format!(
                "{}: {}",
                self.options.compiler,
                self.options.compiler_version()?
            ),
            compiler_flags: &sbmlsim_c::FLAGS,
        };
        let model = CModel::new(library, &source.description)?;
        Ok(LoadedModel {
            desc: Arc::new(source.description.clone()),
            identity: Arc::new(()),
            max_memory: self.max_memory,
            code: ModelCode::C(CompiledC {
                timeout: self.timeout,
                model,
                provenance,
                private_cache: self.private_cache.clone(),
            }),
        })
    }
}

impl LoadedModel {
    /// The compiler and library of a model using native C execution.
    pub fn native_c_provenance(&self) -> Option<&NativeCProvenance> {
        match &self.code {
            ModelCode::C(code) => Some(&code.provenance),
            #[cfg(feature = "wasm-runtime")]
            ModelCode::Wasm(_) => None,
        }
    }
}
