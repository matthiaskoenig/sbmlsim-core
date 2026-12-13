# Installation

Releases are two packages of the same name, built from the same tag with the same `engine.wasm` and `mathlib.wasm`:

```bash
pip install sbmlsim-core   # the compiler and the engine for python 3.12 or newer, see Python
npm install sbmlsim-core   # the JavaScript host for browsers and Node, see JavaScript
```

The crates are not published; Rust users depend on a git tag (see [Rust](rust.md)). The rest of this page builds sbmlsim-core from a checkout.

The native Rust, command-line and Python hosts cache compiled Wasmtime modules in the platform cache directory (see [Compilation cache](python.md#compilation-cache)). The JavaScript host does not cache.

## Toolchain

User-level installs only. `rust-toolchain.toml` pins Rust 1.100.1 with the targets `wasm32-wasip1` and `wasm32-unknown-unknown`; rustup installs it on first use.

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source $HOME/.cargo/env
rustup target add wasm32-wasip1 wasm32-unknown-unknown
cargo install wasmtime-cli --version 51.0.1 --locked
# wasi-sdk 34 (the version of CI and of the build scripts): unpack
# https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-34/wasi-sdk-34.0-x86_64-linux.tar.gz to ~/opt/wasi-sdk
export WASI_SDK_PATH=$HOME/opt/wasi-sdk
```

SUNDIALS is a git submodule (`third_party/sundials`); the files of AMD and SuiteSparse_config, the ordering of the sparse solver, are copied into `third_party/amd`:

```bash
git clone --recurse-submodules https://github.com/matthiaskoenig/sbmlsim-core
```

Node 20 or newer runs the JavaScript host and its tests. [uv](https://docs.astral.sh/uv/) runs the Python scripts in `scripts/`.

## Building

`cargo build` builds `engine.wasm` (wasm32-wasip1, C solvers compiled with the clang of wasi-sdk from `WASI_SDK_PATH`) and `mathlib.wasm` (wasm32-unknown-unknown) and embeds them in `sbmlsim-host`. `SBMLSIM_CORE_WASM_DIR` names a directory of prebuilt modules instead.

```bash
export PATH=$HOME/.cargo/bin:$PATH WASI_SDK_PATH=$HOME/opt/wasi-sdk
cargo build --release -p sbmlsim-cli          # the command line target/release/sbmlsim-core
./target/release/sbmlsim-core runtime -o js/runtime
```

`sbmlsim-core runtime -o DIR` writes `engine.wasm`, `mathlib.wasm` and `THIRD_PARTY.md` into a directory. The JavaScript host looks in `js/runtime` by default.

A source build of the python package compiles C (SUNDIALS and AMD, and mimalloc on every target but macOS) with the C compiler of the target. Linux wheels are `manylinux_2_28`.

On Windows, the native C solvers need the `clang` of [LLVM](https://releases.llvm.org/) on the path, unless `CC` names another compiler; MSVC's `cl` cannot compile them.

## Requirements of the hosts

- **SIMD.** `engine.wasm` uses fixed-width WebAssembly SIMD; a host without SIMD cannot instantiate it. wasmtime, Node and current browsers (Chrome 91, Firefox 89, Safari 16.4 and later) support it.
- **Memory.** An instance grows to at most 4 GiB, the whole wasm32 address space.
- **Default Rust host and CLI.** A minimal Wasmtime build running the embedded WebAssembly engine, without the native C solvers. Its WASI adapter captures stdout and stderr (up to 1 MiB each), exposes an empty environment, and rejects process exit, clocks, randomness, filesystem and socket operations.
- **Native engine.** `cargo build -p sbmlsim-cli --features native` enables `bench --host native`.

## Checks

```bash
cargo fmt --check
cargo check -p sbmlsim-host -p sbmlsim-cli --no-default-features
cargo clippy --all-targets --all-features -- -D warnings
cargo clippy -p sbmlsim-csolvers --all-targets --target wasm32-wasip1 -- -D warnings
cargo clippy -p sbmlsim-engine --all-targets --target wasm32-wasip1 -- -D warnings
cargo clippy -p sbmlsim-engine --lib --features exports --target wasm32-wasip1 -- -D warnings
cargo test --all-features
cargo build -p sbmlsim-compiler --target wasm32-unknown-unknown
node --test js/test
```

The JavaScript tests build the command line (or use `SBMLSIM_CORE_CLI`) and compare every passing case of the prepared SBML Test Suite with the wasmtime host; without the prepared cases they are skipped.

## Documentation

These pages are built with [Zensical](https://zensical.org/) from `docs/` and `zensical.toml` into `site/`:

```bash
uvx --from zensical==0.1.0 zensical build --clean
uvx --from zensical==0.1.0 zensical serve      # a preview on http://localhost:8000
```

The `docs` workflow builds them on every push and pull request to `develop` and publishes them from `develop` to [GitHub Pages](https://matthiaskoenig.github.io/sbmlsim-core/).
