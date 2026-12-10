# Licenses

The code of sbmlsim-core is MIT licensed (`LICENSE`, Copyright (c) 2026 Matthias König).

## The engine

`engine.wasm` statically links libraries which the crate `sbmlsim-csolvers` compiles from the git submodules in `third_party`:

| library | version | license |
|---|---|---|
| SUNDIALS (CVODES and its vectors, matrices and linear solvers) | 7.9.0 | BSD-3-Clause |
| KLU (SuiteSparse 7.14.1) | 2.3.6 | LGPL-2.1-or-later |
| BTF (SuiteSparse 7.14.1) | 2.3.3 | LGPL-2.1-or-later |
| AMD (SuiteSparse 7.14.1) | 3.3.4 | BSD-3-Clause |
| COLAMD (SuiteSparse 7.14.1) | 3.3.5 | BSD-3-Clause |
| SuiteSparse_config | 7.14.1 | BSD-3-Clause |

`engine.wasm` is therefore under `MIT AND BSD-3-Clause AND LGPL-2.1-or-later`, and so is every package which builds or contains it:

- the crates `sbmlsim-csolvers`, `sbmlsim-host` and `sbmlsim-cli` (the last two embed `engine.wasm`),
- the JavaScript package, whose runtime is `engine.wasm`,
- the python package `sbmlsim-core`, whose extension embeds it (its wheel carries `LICENSE` and `THIRD_PARTY.md`).

A page which serves `engine.wasm` distributes it under these licenses.

## The renderer

`plot.wasm`, the figure renderer (the crate `sbmlsim-plot-wasm`), contains the crate charton 0.9.1 (Apache-2.0) and permissive crates whose Apache-2.0 or MIT option is used. `sbmlsim-host`, `sbmlsim-cli` and the JavaScript package, which carry it, are therefore under `MIT AND BSD-3-Clause AND LGPL-2.1-or-later AND Apache-2.0`.

The python package also links the renderer natively with its PNG output (resvg and its crates, among them arrayref under BSD-2-Clause, slotmap and zlib-rs under Zlib, yoke and zerofrom under Unicode-3.0) and embeds the fonts Inter, Noto Sans Mono and Noto Sans Math (OFL-1.1). Its wheel is under `MIT AND BSD-3-Clause AND LGPL-2.1-or-later AND Apache-2.0 AND BSD-2-Clause AND Zlib AND Unicode-3.0 AND OFL-1.1`. `THIRD_PARTY.md` lists these crates with their license texts.

## LGPL components

KLU and BTF are under the GNU Lesser General Public License 2.1 or later and are linked statically into `engine.wasm`. Their complete source is in the submodule, and the complete source of `engine.wasm` and its build are in the repository (`cargo build`, or `SBMLSIM_CORE_WASM_DIR` for an `engine.wasm` built otherwise). A recipient can modify KLU or BTF, rebuild `engine.wasm` and use it with the hosts in place of the distributed one.

## Other components

Also compiled in, under permissive licenses whose texts are in their sources:

| where | components |
|---|---|
| every module | the Rust standard library (MIT OR Apache-2.0) |
| `engine.wasm` | serde, serde_json, itoa, rand_core, rand_pcg, thiserror (MIT OR Apache-2.0); memchr (Unlicense OR MIT); zmij (MIT); wasi-libc (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT, with parts of musl under MIT) |
| `mathlib.wasm` | libm (MIT) |
| `compiler.wasm` (for PEtab fits) | basin, rand, rand_core, rand_chacha, rand_distr, ppv-lite86, num-traits, bitflags (MIT OR Apache-2.0); zerocopy (BSD-2-Clause OR Apache-2.0 OR MIT); pkpdutils-core (MIT) |
| `model.wasm` | no third-party code |
| python extension (all targets but macOS) | mimalloc 3.3.2 (MIT, through the crate `libmimalloc-sys`), the allocator of the extension; in no wasm module or other package (see [Python](python.md#compile-and-simulate)) |
| native Wasmtime hosts | Zstandard 1.5.7 and its Rust wrappers `zstd`, `zstd-safe`, `zstd-sys` (BSD-3-Clause), for the persistent compilation cache; in no wasm module or JavaScript package |

The texts of mimalloc and Zstandard are in `THIRD_PARTY.md` as well, which every wheel carries whether or not its platform links them.

## Third-party notices

`THIRD_PARTY.md` in the repository root has the versions, the submodule commits, the complete license texts and how to rebuild `engine.wasm` with a modified KLU or BTF. `sbmlsim-core runtime -o DIR` writes it next to `engine.wasm` and `mathlib.wasm`, so a page which serves the runtime can serve the notices beside it. `sbmlsim_host::THIRD_PARTY_NOTICES` holds the same text.
