//! Optional caching of portable compiler artifacts, before Wasmtime compilation.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;

use sbmlsim_abi::{JacobianChoice, ModelDescription};
use sbmlsim_compiler::{CompileError, CompileOptions, CompiledModel};
use sha2::{Digest, Sha256};

const MAGIC: &[u8] = b"sbmlsim-model/2\0";
// Oversized entries are not needed for a cache hit. Limit reads of damaged or sparse files;
// a larger valid model still compiles normally without using its cache entry.
const MAX_ENTRY_BYTES: u64 = 256 * 1024 * 1024;

/// A directory of portable `model.wasm` and description artifacts. Cache failures and
/// corrupt entries fall back to compilation. This does not cache simulation state.
/// Use a directory whose writers are trusted, as for Wasmtime's machine-code cache.
#[derive(Debug, Clone)]
pub struct ArtifactCache {
    directory: PathBuf,
}

impl ArtifactCache {
    /// Selects the cache directory. It is created only after a successful compilation.
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    /// Compiles SBML or reads the artifact for the same source, options and compiler build.
    /// File system failures never replace a compiler error or prevent compilation.
    pub fn compile(
        &self,
        sbml: &str,
        options: &CompileOptions,
    ) -> Result<CompiledModel, CompileError> {
        let key = Self::key(sbml, options);
        if let Some(compiled) = self.read(&key) {
            return Ok(compiled);
        }
        let compiled = sbmlsim_compiler::compile(sbml, options)?;
        self.write(&key, &compiled);
        Ok(compiled)
    }

    fn key(sbml: &str, options: &CompileOptions) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(MAGIC);
        hash.update(env!("SBMLSIM_COMPILER_FINGERPRINT"));
        hash.update([
            u8::from(options.optimize),
            u8::from(options.parameter_jacobian),
            match options.jacobian {
                JacobianChoice::Auto => 0,
                JacobianChoice::Analytic => 1,
                JacobianChoice::DifferenceQuotient => 2,
            },
        ]);
        hash.update((options.driven.len() as u64).to_le_bytes());
        for id in &options.driven {
            hash.update((id.len() as u64).to_le_bytes());
            hash.update(id.as_bytes());
        }
        hash.update(sbml.as_bytes());
        hash.finalize().into()
    }

    fn path(&self, key: &[u8; 32]) -> PathBuf {
        let name: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
        self.directory.join(format!("{name}.model"))
    }

    fn read(&self, key: &[u8; 32]) -> Option<CompiledModel> {
        let mut file = File::open(self.path(key)).ok()?;
        if file.metadata().ok()?.len() > MAX_ENTRY_BYTES {
            return None;
        }
        let header = MAGIC.len() + 64;
        let mut prefix = vec![0; header];
        file.read_exact(&mut prefix).ok()?;
        if prefix.get(..MAGIC.len())? != MAGIC || prefix.get(MAGIC.len()..MAGIC.len() + 32)? != key
        {
            return None;
        }
        let mut payload = Vec::new();
        file.take(MAX_ENTRY_BYTES + 1)
            .read_to_end(&mut payload)
            .ok()?;
        if payload.len() as u64 > MAX_ENTRY_BYTES {
            return None;
        }
        let checksum: [u8; 32] = Sha256::digest(&payload).into();
        if prefix.get(MAGIC.len() + 32..header)? != checksum {
            return None;
        }
        let length = u64::from_le_bytes(payload.get(..8)?.try_into().ok()?);
        let length = usize::try_from(length).ok()?;
        let end = 8usize.checked_add(length)?;
        // Public ABI JSON intentionally normalizes NaNs and cannot represent infinite
        // optional delays. The private cache keeps the original bits alongside that JSON.
        let (mut description, initials, delay): (ModelDescription, Vec<u64>, Option<u64>) =
            serde_json::from_slice(payload.get(end..)?).ok()?;
        if initials.len() != description.states.len() + description.parameters.len() {
            return None;
        }
        for (entity, bits) in description
            .states
            .iter_mut()
            .chain(&mut description.parameters)
            .zip(initials)
        {
            entity.initial = f64::from_bits(bits);
        }
        description.max_delay = delay.map(f64::from_bits);
        Some(CompiledModel {
            wasm: payload.get(8..end)?.to_vec(),
            description,
        })
    }

    fn write(&self, key: &[u8; 32], compiled: &CompiledModel) {
        let initials: Vec<u64> = compiled
            .description
            .states
            .iter()
            .chain(&compiled.description.parameters)
            .map(|entity| entity.initial.to_bits())
            .collect();
        let Ok(description) = serde_json::to_vec(&(
            &compiled.description,
            initials,
            compiled.description.max_delay.map(f64::to_bits),
        )) else {
            return;
        };
        let mut payload = Vec::with_capacity(8 + compiled.wasm.len() + description.len());
        payload.extend_from_slice(&(compiled.wasm.len() as u64).to_le_bytes());
        payload.extend_from_slice(&compiled.wasm);
        payload.extend_from_slice(&description);
        if payload.len() as u64 + MAGIC.len() as u64 + 64 > MAX_ENTRY_BYTES {
            return;
        }
        let checksum: [u8; 32] = Sha256::digest(&payload).into();
        let publish = || -> std::io::Result<()> {
            fs::create_dir_all(&self.directory)?;
            let mut file = tempfile::NamedTempFile::new_in(&self.directory)?;
            file.write_all(MAGIC)?;
            file.write_all(key)?;
            file.write_all(&checksum)?;
            file.write_all(&payload)?;
            file.persist(self.path(key)).map_err(|error| error.error)?;
            Ok(())
        };
        let _ = publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SBML: &str = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
        level="3" version="2"><model id="m"><listOfParameters>
        <parameter id="k" value="0.12345678901234568" constant="true"/>
        </listOfParameters></model></sbml>"#;

    #[test]
    fn artifacts_round_trip_and_corruption_falls_back() {
        let directory = tempfile::tempdir().unwrap();
        let cache = ArtifactCache::new(directory.path().join("models"));
        let options = CompileOptions::default();
        let expected = cache.compile(SBML, &options).unwrap();
        let key = ArtifactCache::key(SBML, &options);
        assert_eq!(cache.read(&key).unwrap(), expected);
        let original = fs::read(cache.path(&key)).unwrap();
        let mut broken = original.clone();
        *broken.last_mut().unwrap() ^= 1;
        fs::write(cache.path(&key), broken).unwrap();
        assert!(cache.read(&key).is_none());
        assert_eq!(cache.compile(SBML, &options).unwrap(), expected);
        assert_eq!(fs::read(cache.path(&key)).unwrap(), original);
        for length in [0, MAGIC.len(), MAGIC.len() + 64, original.len() - 1] {
            fs::write(cache.path(&key), &original[..length]).unwrap();
            assert!(cache.read(&key).is_none());
            assert_eq!(cache.compile(SBML, &options).unwrap(), expected);
        }
    }

    #[test]
    fn driven_species_and_order_change_cache_keys() {
        let key = |ids: &[&str]| {
            ArtifactCache::key(
                SBML,
                &CompileOptions {
                    driven: ids.iter().map(|id| id.to_string()).collect(),
                    ..CompileOptions::default()
                },
            )
        };
        assert_ne!(key(&[]), key(&["a"]));
        assert_ne!(key(&["a", "bc"]), key(&["ab", "c"]));
        assert_ne!(key(&["a", "b"]), key(&["b", "a"]));
    }

    #[test]
    fn sources_and_options_do_not_share_entries() {
        let directory = tempfile::tempdir().unwrap();
        let cache = ArtifactCache::new(directory.path().to_path_buf());
        let default = CompileOptions::default();
        let options = [
            default.clone(),
            CompileOptions {
                optimize: false,
                ..default.clone()
            },
            CompileOptions {
                parameter_jacobian: false,
                ..default.clone()
            },
            CompileOptions {
                jacobian: JacobianChoice::DifferenceQuotient,
                ..default.clone()
            },
            CompileOptions {
                jacobian: JacobianChoice::Analytic,
                ..default.clone()
            },
        ];
        for option in &options {
            let compiled = cache.compile(SBML, option).unwrap();
            assert_eq!(compiled, sbmlsim_compiler::compile(SBML, option).unwrap());
        }
        let changed = SBML.replace("0.12345678901234568", "0.25");
        cache.compile(&changed, &default).unwrap();
        assert_eq!(
            fs::read_dir(directory.path()).unwrap().count(),
            options.len() + 1
        );
    }

    #[test]
    fn unavailable_cache_preserves_compiler_results_and_errors() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("file");
        fs::write(&file, "not a directory").unwrap();
        let cache = ArtifactCache::new(file.join("cache"));
        let options = CompileOptions::default();
        assert_eq!(
            cache.compile(SBML, &options).unwrap(),
            sbmlsim_compiler::compile(SBML, &options).unwrap()
        );
        assert_eq!(
            cache.compile("invalid", &options).unwrap_err().to_string(),
            sbmlsim_compiler::compile("invalid", &options)
                .unwrap_err()
                .to_string()
        );
    }

    #[test]
    fn concurrent_publishers_produce_one_complete_entry() {
        let directory = tempfile::tempdir().unwrap();
        let cache = ArtifactCache::new(directory.path().to_path_buf());
        let expected = sbmlsim_compiler::compile(SBML, &CompileOptions::default()).unwrap();
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| cache.compile(SBML, &CompileOptions::default()).unwrap()))
                .collect();
            for handle in handles {
                assert_eq!(handle.join().unwrap(), expected);
            }
        });
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
        assert_eq!(
            cache
                .read(&ArtifactCache::key(SBML, &CompileOptions::default()))
                .unwrap(),
            expected
        );
    }

    #[test]
    fn cache_preserves_nonfinite_payloads_signed_zero_and_optional_delay() {
        let directory = tempfile::tempdir().unwrap();
        let cache = ArtifactCache::new(directory.path().to_path_buf());
        let key = ArtifactCache::key(SBML, &CompileOptions::default());
        let mut compiled = sbmlsim_compiler::compile(SBML, &CompileOptions::default()).unwrap();
        for bits in [
            0x7ff8_0000_0000_0001,
            0xfff8_0000_0000_0042,
            f64::INFINITY.to_bits(),
            f64::NEG_INFINITY.to_bits(),
            (-0.0f64).to_bits(),
            1,
        ] {
            compiled.description.parameters[0].initial = f64::from_bits(bits);
            compiled.description.max_delay = Some(f64::from_bits(bits));
            cache.write(&key, &compiled);
            let hit = cache.read(&key).unwrap();
            assert_eq!(hit.wasm, compiled.wasm);
            assert_eq!(hit.description.parameters[0].initial.to_bits(), bits);
            assert_eq!(hit.description.max_delay.unwrap().to_bits(), bits);
        }
        compiled.description.max_delay = None;
        cache.write(&key, &compiled);
        assert!(cache.read(&key).unwrap().description.max_delay.is_none());
    }

    #[test]
    fn cached_initial_assignment_keeps_nan_bits() {
        let directory = tempfile::tempdir().unwrap();
        let cache = ArtifactCache::new(directory.path().to_path_buf());
        let sbml = SBML.replace(
            "</model>",
            r#"<listOfInitialAssignments>
            <initialAssignment symbol="k"><math xmlns="http://www.w3.org/1998/Math/MathML">
            <apply><divide/><cn>0</cn><cn>0</cn></apply></math></initialAssignment>
            </listOfInitialAssignments></model>"#,
        );
        let first = cache.compile(&sbml, &CompileOptions::default()).unwrap();
        let second = cache.compile(&sbml, &CompileOptions::default()).unwrap();
        assert!(first.description.parameters[0].initial.is_nan());
        assert_eq!(
            first.description.parameters[0].initial.to_bits(),
            second.description.parameters[0].initial.to_bits()
        );
        assert_eq!(first.wasm, second.wasm);
    }

    #[test]
    fn oversized_sparse_corruption_is_ignored_before_allocation() {
        let directory = tempfile::tempdir().unwrap();
        let cache = ArtifactCache::new(directory.path().to_path_buf());
        let options = CompileOptions::default();
        let key = ArtifactCache::key(SBML, &options);
        let file = File::create(cache.path(&key)).unwrap();
        file.set_len(MAX_ENTRY_BYTES + 1).unwrap();
        assert!(cache.read(&key).is_none());
        assert_eq!(
            cache.compile(SBML, &options).unwrap(),
            sbmlsim_compiler::compile(SBML, &options).unwrap()
        );
    }
}
