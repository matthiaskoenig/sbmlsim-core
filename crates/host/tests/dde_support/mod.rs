//! Exercise the same delay fixture through each supported model and engine combination.
use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_host::{LoadedModel, Runtime};
use std::ops::Deref;
use std::sync::OnceLock;

pub struct Models {
    wasm: LoadedModel,
    #[cfg(feature = "native")]
    pub native_c: LoadedModel,
}
impl Deref for Models {
    type Target = LoadedModel;
    fn deref(&self) -> &Self::Target {
        &self.wasm
    }
}
pub fn load(xml: &str) -> Models {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    let compiled = compile(xml, &CompileOptions::default()).unwrap();
    let wasm = RUNTIME
        .get_or_init(|| Runtime::embedded().unwrap())
        .load(&compiled.wasm, &compiled.description)
        .unwrap();
    #[cfg(feature = "native")]
    let native_c = {
        use sbmlsim_host::{ModuleCache, NativeCRuntime};
        static C: OnceLock<NativeCRuntime> = OnceLock::new();
        C.get_or_init(|| NativeCRuntime::new(None, ModuleCache::Default).unwrap())
            .load_sbml(xml, &[])
            .unwrap()
    };
    Models {
        wasm,
        #[cfg(feature = "native")]
        native_c,
    }
}
