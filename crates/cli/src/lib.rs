//! The library of the command line of sbmlsim-core: the runner of the SBML Test Suite, the
//! benchmark and the CSV of a result.

pub mod bench;
pub mod csv;
pub mod scaling;
pub mod testsuite;

/// The values of `--native-backend`.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeBackendArg {
    /// The JIT of the process (Cranelift); the C target for a model it does not compile.
    Jit,
    /// The C target, compiled with the C compiler of the machine.
    C,
    /// The JIT at once, the library of the C target from when it is compiled.
    Tiered,
}

impl NativeBackendArg {
    /// The backend of the native runtime.
    pub fn backend(self) -> sbmlsim_host::NativeBackend {
        match self {
            NativeBackendArg::Jit => sbmlsim_host::NativeBackend::Jit,
            NativeBackendArg::C => sbmlsim_host::NativeBackend::C,
            NativeBackendArg::Tiered => sbmlsim_host::NativeBackend::Tiered,
        }
    }
}
