# Licenses

The code of sbmlsim-core is MIT licensed (`LICENSE`, Copyright (c) 2026 Matthias König), and every package declares that license: `MIT` in `Cargo.toml` of the crates (`MIT AND BSD-3-Clause` for `sbmlsim-sparse-lu`, which contains the port of AMD below), in `pyproject.toml` of the python package and in `package.json` of the npm package. Below is the third-party code each artifact contains, which keeps its own license. The wheel (`license-files`) and the npm package (`runtime/THIRD_PARTY.md`) ship `THIRD_PARTY.md` with the notices and license texts of that code, as its licenses ask of a binary distribution: BSD-3-Clause (SUNDIALS, AMD, tiny-skia, the Sobol' direction numbers) to reproduce the copyright notice, the conditions and the disclaimer in the materials of the distribution; Apache-2.0 (charton, MiniJinja and the crates used under it) a copy of the license; MIT, BSD-2-Clause, Unicode-3.0 and OFL-1.1 (the fonts) their notices with every copy.

## The engine

`engine.wasm` statically links SUNDIALS ([Hindmarsh et al. 2005](references.md#hindmarsh2005)) from its submodule in `crates/csolvers/sundials` and contains AMD ([Amestoy et al. 1996](references.md#amestoy1996), [2004](references.md#amestoy2004)), ported to Rust in the crate `sbmlsim-sparse-lu` (`crates/sparse-lu/src/amd.rs`, which gives the permutations of the C of AMD bit for bit):

| library | version | license |
|---|---|---|
| SUNDIALS (CVODES, IDA and their vectors, matrices and linear solvers) | 7.9.0 | BSD-3-Clause |
| AMD (SuiteSparse 7.14.1), ported to Rust | 3.3.4 | BSD-3-Clause |

The sparse direct linear solver of the integrators is the crate `sbmlsim-sparse-lu` of this repository (MIT, but its port of AMD under BSD-3-Clause), which orders its matrices with AMD. So `engine.wasm`, and every package which builds or contains it (the crates `sbmlsim-sparse-lu`, `sbmlsim-csolvers`, `sbmlsim-host` and `sbmlsim-cli`, the JavaScript package and the python wheel), contains code under BSD-3-Clause next to the MIT code of sbmlsim-core, and only permissively licensed third-party code. A page which serves `engine.wasm` distributes that code and serves `THIRD_PARTY.md` with it (`sbmlsim-core runtime -o DIR` writes both).

## The renderer

`plot.wasm` (the crate `sbmlsim-plot-wasm`) contains charton 0.10.1 (Apache-2.0) and permissive crates used under their Apache-2.0 or MIT option. `sbmlsim-host`, `sbmlsim-cli`, the JavaScript package and the wheel carry it.

The python package also links the renderer natively with PNG output (resvg 0.51 and its crates, among them tiny-skia under BSD-3-Clause, arrayref under BSD-2-Clause, slotmap, foldhash and zlib-rs under Zlib, yoke, zerofrom and the Unicode data of harfrust under Unicode-3.0) and embeds the fonts Inter, Noto Sans Mono and Noto Sans Math (OFL-1.1). The README lists every third-party crate of the wheel and of the npm package with its license.

## Other components

Also compiled in, under permissive licenses (texts in their sources):

| where | components |
|---|---|
| every module | the Rust standard library (MIT OR Apache-2.0) |
| `engine.wasm` | serde, serde_json, itoa, rand_core, rand_pcg, thiserror (MIT OR Apache-2.0); memchr (Unlicense OR MIT); zmij (MIT); wasi-libc (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT, with parts of musl under MIT) |
| `mathlib.wasm` | libm (MIT) |
| `compiler.wasm` (for PEtab fits) | basin, rand, rand_core, rand_chacha, rand_distr, ppv-lite86, num-traits, bitflags (MIT OR Apache-2.0); zerocopy (BSD-2-Clause OR Apache-2.0 OR MIT); pkpdutils-core (MIT) |
| `model.wasm` | no third-party code |
| the C of a native model (`sbmlsim-c`: python extension, command line) | `exp`, `log` and `pow` of ARM optimized-routines (MIT); `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `sinh`, `cosh`, `tanh`, `log1p`, `expm1`, `erf` and `erfc` of libm (MIT, from musl and the fdlibm of Sun Microsystems, whose notice the C carries) |
| python extension (all targets but macOS) | mimalloc 2.3.2 (MIT, through `libmimalloc-sys`), its allocator |
| native Wasmtime hosts (`sbmlsim-host` with `wasm-runtime`, the command line; built from source) | Zstandard 1.6.0 and its Rust wrappers `zstd`, `zstd-safe`, `zstd-sys` (BSD-3-Clause), for the compilation cache; `directories`, `dirs-sys` (MIT OR Apache-2.0) and `option-ext` (MPL-2.0), which locate it; in no wheel, no wasm module and no npm package |

## Third-party notices

`THIRD_PARTY.md` in the repository root has the versions, the commits of the sources and the complete license texts (mimalloc included, in every wheel). `sbmlsim-core runtime -o DIR` writes it next to `engine.wasm` and `mathlib.wasm`; `sbmlsim_host::THIRD_PARTY_NOTICES` holds it too.
