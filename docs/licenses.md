# Licenses

The code of sbmlsim-core is MIT licensed (`LICENSE`, Copyright (c) 2026 Matthias König), and every package declares that license: `MIT` in `Cargo.toml` of the crates, in `pyproject.toml` of the python package and in `package.json` of the npm package. Below is the third-party code each artifact contains, which keeps its own license. The wheel (`license-files`) and the npm package (`runtime/THIRD_PARTY.md`) ship `THIRD_PARTY.md` with the notices and license texts of that code, as its licenses ask of a binary distribution: BSD-3-Clause (SUNDIALS, AMD, COLAMD, tiny-skia, the Sobol' direction numbers) to reproduce the copyright notice, the conditions and the disclaimer in the materials of the distribution; LGPL-2.1 (KLU and BTF, linked statically) a copy of the license, a prominent notice of the use of the library and the means to relink it (below); Apache-2.0 (charton, MiniJinja and the crates used under it) a copy of the license; MIT, BSD-2-Clause, Unicode-3.0 and OFL-1.1 (the fonts) their notices with every copy.

## The engine

`engine.wasm` statically links these libraries from the submodules in `third_party`:

| library | version | license |
|---|---|---|
| SUNDIALS (CVODES and its vectors, matrices and linear solvers) | 7.9.0 | BSD-3-Clause |
| KLU (SuiteSparse 7.14.1) | 2.3.6 | LGPL-2.1-or-later |
| BTF (SuiteSparse 7.14.1) | 2.3.3 | LGPL-2.1-or-later |
| AMD (SuiteSparse 7.14.1) | 3.3.4 | BSD-3-Clause |
| COLAMD (SuiteSparse 7.14.1) | 3.3.5 | BSD-3-Clause |
| SuiteSparse_config | 7.14.1 | BSD-3-Clause |

So `engine.wasm`, and every package which builds or contains it (the crates `sbmlsim-csolvers`, `sbmlsim-host` and `sbmlsim-cli`, the JavaScript package and the python wheel), contains code under BSD-3-Clause and LGPL-2.1-or-later next to the MIT code of sbmlsim-core. A page which serves `engine.wasm` distributes that code and serves `THIRD_PARTY.md` with it (`sbmlsim-core runtime -o DIR` writes both).

## The renderer

`plot.wasm` (the crate `sbmlsim-plot-wasm`) contains charton 0.9.2 (Apache-2.0) and permissive crates used under their Apache-2.0 or MIT option. `sbmlsim-host`, `sbmlsim-cli`, the JavaScript package and the wheel carry it.

The python package also links the renderer natively with PNG output (resvg 0.51 and its crates, among them tiny-skia under BSD-3-Clause, arrayref under BSD-2-Clause, slotmap, foldhash and zlib-rs under Zlib, yoke, zerofrom and the Unicode data of harfrust under Unicode-3.0) and embeds the fonts Inter, Noto Sans Mono and Noto Sans Math (OFL-1.1). The README lists every third-party crate of the wheel and of the npm package with its license.

## LGPL components

KLU and BTF (LGPL-2.1-or-later) are linked statically into `engine.wasm`. Their source, and the source and build of `engine.wasm`, are in the repository (`cargo build`; `SBMLSIM_CORE_WASM_DIR` takes one built otherwise). A recipient can modify KLU or BTF, rebuild `engine.wasm` and use it with the hosts in place of the distributed one.

## Other components

Also compiled in, under permissive licenses (texts in their sources):

| where | components |
|---|---|
| every module | the Rust standard library (MIT OR Apache-2.0) |
| `engine.wasm` | serde, serde_json, itoa, rand_core, rand_pcg, thiserror (MIT OR Apache-2.0); memchr (Unlicense OR MIT); zmij (MIT); wasi-libc (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT, with parts of musl under MIT) |
| `mathlib.wasm` | libm (MIT) |
| `compiler.wasm` (for PEtab fits) | basin, rand, rand_core, rand_chacha, rand_distr, ppv-lite86, num-traits, bitflags (MIT OR Apache-2.0); zerocopy (BSD-2-Clause OR Apache-2.0 OR MIT); pkpdutils-core (MIT) |
| `model.wasm` | no third-party code |
| python extension (all targets but macOS) | mimalloc 2.3.2 (MIT, through `libmimalloc-sys`), its allocator |
| native Wasmtime hosts (`sbmlsim-host` with `wasm-runtime`, the command line; built from source) | Zstandard 1.6.0 and its Rust wrappers `zstd`, `zstd-safe`, `zstd-sys` (BSD-3-Clause), for the compilation cache; `directories`, `dirs-sys` (MIT OR Apache-2.0) and `option-ext` (MPL-2.0), which locate it; in no wheel, no wasm module and no npm package |

## Third-party notices

`THIRD_PARTY.md` in the repository root has the versions, the submodule commits, the complete license texts (mimalloc included, in every wheel) and how to rebuild `engine.wasm` with a modified KLU or BTF. `sbmlsim-core runtime -o DIR` writes it next to `engine.wasm` and `mathlib.wasm`; `sbmlsim_host::THIRD_PARTY_NOTICES` holds it too.
