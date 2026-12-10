# Installation

Releases of sbmlsim-core are two packages of the same name, built from the same tag with the same `engine.wasm` and `mathlib.wasm`:

```bash
pip install sbmlsim-core   # the compiler and the engine for python 3.12 or newer, see Python
npm install sbmlsim-core   # the JavaScript host for browsers and Node, see JavaScript
```

The crates are not published; Rust users depend on a git tag (see [Rust](rust.md)). The rest of this page builds sbmlsim-core from a checkout: the command line, the runtime and the python package.

The native Rust, command-line and Python hosts cache compiled Wasmtime modules in the platform cache directory; a cache failure falls back to compilation. Python can choose the directory or turn the cache off with `Runtime(cache_dir=...)` or `Runtime(cache=False)`, see [Compilation cache](python.md#compilation-cache). The JavaScript host does not cache.

## Toolchain

User-level installs only, no system packages. The Rust toolchain is pinned in `rust-toolchain.toml` (1.100.0 with the targets `wasm32-wasip1` and `wasm32-unknown-unknown`); rustup installs it on first use in the repository.

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source $HOME/.cargo/env
rustup target add wasm32-wasip1 wasm32-unknown-unknown
cargo install wasmtime-cli --version 50.0.1 --locked
# wasi-sdk 34 (the version of CI and of the build scripts): unpack
# https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-34/wasi-sdk-34.0-x86_64-linux.tar.gz to ~/opt/wasi-sdk
export WASI_SDK_PATH=$HOME/opt/wasi-sdk
```

The C solvers are git submodules (`third_party/sundials`, `third_party/SuiteSparse`), so clone with them:

```bash
git clone --recurse-submodules https://github.com/matthiaskoenig/sbmlsim-core
```

Node 20 or newer runs the JavaScript host and its tests (CI uses Node 24). [uv](https://docs.astral.sh/uv/) runs the Python scripts in `scripts/`, which prepare models and the SBML Test Suite and compute the roadrunner references.

## Building

`cargo build` builds `engine.wasm` (wasm32-wasip1, the C solvers compiled with the clang of wasi-sdk from `WASI_SDK_PATH`) and `mathlib.wasm` (wasm32-unknown-unknown) in the build script of `sbmlsim-host`, which embeds them. `SBMLSIM_CORE_WASM_DIR` names a directory of prebuilt modules instead.

```bash
export PATH=$HOME/.cargo/bin:$PATH WASI_SDK_PATH=$HOME/opt/wasi-sdk
cargo build --release -p sbmlsim-cli          # the command line target/release/sbmlsim-core
./target/release/sbmlsim-core runtime -o js/runtime
```

`sbmlsim-core runtime -o DIR` writes `engine.wasm`, `mathlib.wasm` and the notices of the engine's libraries (`THIRD_PARTY.md`) into a directory. `js/runtime` (gitignored) is where the JavaScript host looks by default.

The python extension links the native engine it simulates on (`crates/csolvers`: SUNDIALS CVODE and SuiteSparse KLU from `third_party`) and, on every target but macOS, the mimalloc allocator (`crates/python/src/lib.rs`). A source build of the python package therefore compiles C on every platform, macOS included, with the C compiler of the target. Linux wheels are `manylinux_2_28` with no symbol above `GLIBC_2.28`.

On Windows, the native C solvers (`sbmlsim-csolvers`, linked by the command line and the python package) need the `clang` of [LLVM](https://releases.llvm.org/) on the path, unless `CC` names another compiler. MSVC's `cl` cannot compile them: it reads neither the GNU attributes of the SUNDIALS configuration nor the flags the build script sets.

## Requirements of the hosts

- **SIMD.** `engine.wasm` uses fixed-width WebAssembly SIMD (the C solvers are compiled with `-msimd128`). Results are the same bits as without SIMD, but a host without SIMD cannot instantiate `engine.wasm`. wasmtime, Node and current browsers (Chrome 91, Firefox 89, Safari 16.4 and later) support it.
- **Memory.** An instance grows to at most 4 GiB, the whole wasm32 address space (Node and 64-bit browsers allow that).
- **Default Rust host and CLI.** They use a minimal Wasmtime build and do not link the native C solvers; the embedded WebAssembly engine has its own. Its WASI adapter captures stdout and stderr locally (up to 1 MiB each), exposes an empty environment, and rejects process exit, clocks, randomness, filesystem and socket operations.
- **Native engine.** `cargo build -p sbmlsim-cli --features native` enables `bench --host native`; the native comparison tests run with `cargo test -p sbmlsim-host --features native`.

## Checks

clippy runs with `-D warnings` and the default lints.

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

The JavaScript tests build the command line (or use the one `SBMLSIM_CORE_CLI` names) and compare every passing case of the prepared SBML Test Suite with the wasmtime host (`SBMLSIM_CORE_EXPORT` names the output of `sbmlsim-core testsuite <cases> --export <dir>`). Without the prepared cases those tests are skipped.

## Documentation

These pages are built with [Zensical](https://zensical.org/) from `docs/` and `zensical.toml` into the gitignored `site/`:

```bash
uvx --from zensical==0.1.0 zensical build --clean
uvx --from zensical==0.1.0 zensical serve      # a preview on http://localhost:8000
```

The `docs` workflow builds them on every push and pull request to `develop` and publishes them from `develop` to [GitHub Pages](https://matthiaskoenig.github.io/sbmlsim-core/).
