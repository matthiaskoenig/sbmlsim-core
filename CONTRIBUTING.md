# Contributing

How a release of sbmlsim-core is made and what the continuous integration runs. The toolchain, the build of the engine and the tests are in [Installation](docs/installation.md) and [Test suite](docs/testsuite.md); the documentation is at <https://matthiaskoenig.github.io/sbmlsim-core/>.

`develop` accepts pull requests only. Every change, a release included, goes through a pull request against `develop`.

## Release

A release is prepared on a branch and tagged once its pull request is merged. The tag `vx.y.z` starts `.github/workflows/publish.yml`, which publishes the python package to PyPI and the package to npm with trusted publishing and provenance. The tag is the publication: it cannot be moved or deleted afterwards, and a version on either registry cannot be taken back.

The release builds and tests nothing again. It publishes the wheels and the runtime which the run of `ci.yml` of the push of the tagged commit to `develop` built and tested on exactly this tree (see [Continuous integration](#continuous-integration)).

1. Branch off `develop`: `git switch -c release/x.y.z develop`.
2. Write the release notes in `release-notes/x.y.z.md`; the job `check` of `publish.yml` requires them.
3. Set the version in every place which carries it, not only the manifests:

    | Where | Checked by |
    | --- | --- |
    | `Cargo.toml`: `[workspace.package]` and the `version = "=x.y.z"` of every published crate in `[workspace.dependencies]` (one `sed` over the file), and `Cargo.lock`, which `cargo` refreshes | job `check` of `publish.yml`, against the tag; `cargo` itself for the published crates, which resolves nothing while one is left behind |
    | `js/package.json` and the two entries of `js/package-lock.json` | job `check` of `publish.yml`, against the tag |
    | `CORE_VERSION` of `js/panels.mjs` | `js/prepack.mjs` at `npm pack`, which runs only while the tag publishes |
    | `compiler` of `testdata/golden/model.json` | `cargo test --all-features -p sbmlsim-host`, job `test-host` of `ci.yml` |
    | header and `CORE_VERSION` of `python/sbmlsim_core/web/sbmlsim-core.js`, the inline build of the JavaScript host | `python/tests/test_web.py`, job `wheel (linux-x86_64)` of `ci.yml` |
    | the examples: the CDN URLs of `js/README.md` and `docs/javascript.md`, the compiler of `docs/simulating.md`, the `"x.y"` requirements of the registry dependencies and the `tag = "vX.Y.Z"` git dependencies of `docs/rust.md` | nothing |

    A version left behind in the golden model fails `test-host` and with it every job which builds a wheel, while `testsuite-parity` and `testsuite-cases` stay green.

    `CORE_VERSION` of `js/panels.mjs` is the one version no check of a pull request compares, so a release which gets it wrong fails after the tag exists.

4. Regenerate the inline build, which is never edited by hand: `cd js && npm ci && node build.mjs`, then `node build.mjs --check` compares the committed build with its sources.
5. Make sure everything passes: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test --all-features` (builds `engine.wasm` and needs `WASI_SDK_PATH`, see [Installation](docs/installation.md#building)).
6. Push the branch, open the pull request against `develop` and merge it once the checks are green. The merge starts the run of `ci.yml` on `develop`, which builds and tests all five wheels; a pull request builds the one of linux x86_64 alone.
7. Tag the merged commit on `develop` and push the tag (right after the merge is fine). Check the version first:

    ```bash
    git switch develop
    git pull
    git tag vx.y.z
    git push origin vx.y.z
    ```

    The job `tested on develop` of `publish.yml` waits for the run of `ci.yml` of the tagged commit on `develop` and fails unless it succeeded; once it has, re-run the failed jobs of the release. The release then takes the artifacts of that run (the five wheels `wheel-*`, the runtime `runtime` and the command line `cli`, kept 90 days): the job `wheels` checks that there is one wheel per platform at the version of the tag, the job `js` runs the tests of the JavaScript host against the runtime of the npm package, and only then are both registries published.

    A release is four things, all made by the tag: the python package on PyPI, the package on npm, the published crates of the workspace on crates.io (see [The crates on crates.io](#the-crates-on-cratesio); published by the job `crates` through the trusted publisher of every crate, this repository and `publish.yml`; the job `lint` of `ci.yml` packages them in every pull request), and the GitHub release `sbmlsim-core x.y.z` with the body of `release-notes/x.y.z.md`. The job `github_release` makes the last one only once the three registries carry the version. Nothing of a release is made by hand.

8. Bump the live demo of the documentation, which is vendored from the published npm package and so can only follow the tag: set `NPM_VERSION` of `scripts/demo_assets.py` to the new version, run `uv run scripts/demo_assets.py`, check with `uv run scripts/demo_assets.py --check`, and take `docs/demo/` through a pull request of its own. The page compiles its model with the vendored `compiler.wasm`, so the demo needs no local build. Nothing checks this step either: a demo left behind keeps running the engine of the previous release.

### Dry run

`publish.yml` runs without publishing for a commit of `develop`: everything up to the publication (the version and release notes of the commit, the run of `ci.yml` of its push, its wheels and the JavaScript tests against its runtime), without the jobs `npm`, `pypi` and `github_release`.

```bash
gh workflow run publish.yml --ref develop -f sha=<commit of develop>
```

## Continuous integration

`.github/workflows/ci.yml` runs on every pull request and every push to `develop`; `docs.yml` builds the documentation next to it, and `slow.yml` runs the long tests every night.

| Job | What it runs |
| --- | --- |
| `lint` | `cargo fmt`, `cargo check` and `cargo clippy` of every target and feature, that every crate of crates.io packs and compiles outside the workspace (`scripts/publish_crates.py --package`), and that the python extension has no WebAssembly engine among its dependencies |
| `wasm32-wasip1` | clippy and the tests of every crate built for `wasm32-wasip1` (the engine, its solvers and their sparse LU, sensitivity analysis, statistics, sampling, the chaos fit, the samplers of the posterior and the requests of a fit), which give the bits of their native tests |
| `test` | the tests of the workspace with every feature (`cargo nextest run`, and `cargo test --doc`) but those of the two jobs below |
| `test-fit` | the tests of the fit, PEtab, the fit problems, the scans and the crates on top of them (the compiler of a page, the python extension, the command line) |
| `test-host` | `cargo test --all-features -p sbmlsim-host` |
| `compiler_builds_for_wasm32_unknown_unknown`, `plot_wasm_same_bytes` | the compiler and the figure renderer in wasm, as a page runs them |
| `same_bits_as_wasmtime` | the JavaScript host in Node against the wasmtime host, byte for byte, over every passing case of the SBML Test Suite |
| `testsuite-parity` | the SBML Test Suite against its baselines on the native engine with the model code of the C target: the analytic and the difference Jacobian, without the optimizer, and the composed models of comp |
| `testsuite-cases` | the tests which read the prepared cases of the SBML Test Suite: the runner, the reader, the IR, the compiler and the C target, the bits with and without the optimizer and of split modules |
| `wheels` | `wheels.yml`: on `develop` the runtime once (`runtime`), then one abi3 wheel per platform (the linux wheels linked with zig against glibc 2.28, `SBMLSIM_CORE_WASM_DIR` pointing at the runtime), each installed in a fresh environment and tested: every python from 3.12 to 3.15 on linux x86_64, python 3.12 and 3.15 on linux aarch64 and macOS, python 3.12 on windows. The job of linux x86_64 also runs ruff, the oracles of the exports and of the sensitivity analysis, and the type check of the stub and the tests |
| `prune-caches` | push to `develop` only, after every other job: deletes the cache entries no run restores again (`scripts/prune_caches.py`) |

Every job of a pull request takes a few minutes, and no test runs longer than about a minute and a half. The tests of the workspace are split over `test`, `test-fit` and `test-host`, which run side by side and together run every test once: building and running them all in one job took seven to eight minutes.

- **The tests are built optimized.** `ci.yml` builds the crates of the workspace at `opt-level` 1 with line tables only (`CARGO_PROFILE_DEV_OPT_LEVEL`, `CARGO_PROFILE_DEV_DEBUG`), and `Cargo.toml` the dependencies of every debug build at `opt-level` 2 (`[profile.dev.package."*"]`): the tests keep their debug assertions and run five to twenty times faster, wasmtime and cranelift above all, which compile every model a test of the hosts runs.
- **The long tests run every night.** A test too long for a pull request is ignored with its reason (`#[ignore = "slow, ..."]`, or `"a measurement, ..."` for one which measures), and a pull request runs a shorter test of the same property where there is one. `slow.yml` runs every ignored test in a release build every night and on demand (`gh-axi workflow run slow.yml --ref develop`), but those which need a GPU (see [Rust](docs/rust.md)).
- **A pull request builds one wheel.** It builds and tests the wheel of linux x86_64 on python 3.12, with a runtime it builds itself; the merge to `develop` builds all five wheels and the runtime they share, which is what a release publishes. A run of `ci.yml` by hand on a branch (`gh-axi workflow run ci.yml --ref <branch>`) builds them all as well.

Pull requests and `develop` differ:

- **A newer push to a pull request cancels its running checks.** A run of `develop` is never cancelled, since a release publishes from it.
- **Caches are saved by `develop` only.** The repository cache is limited to 10 GB and caches of pull requests evicted those of `develop`, so every rust cache is saved by `develop` (`save-if`) and restored by pull requests.
    - `same_bits_as_wasmtime` and `testsuite-parity` share the release build of the command line (`shared-key: release-cli`, saved by `same_bits_as_wasmtime`). Every other job keeps its own cache: a cache shared over different features made the jobs rebuild most of their crates (the editable install of the python package took 6.8 instead of 1.4 minutes).
    - The uv cache (`setup-uv`) is saved by `develop` as well, one per wheel (`cache-suffix`), since the jobs of `ci.yml` share the key of ubuntu-latest and the first of them saved it nearly empty.
    - `uvx` runs maturin from a uv cache directory with a random name, and a rust cache built with another zig directory rebuilds every crate despite a full hit, so the rust cache of a wheel carries the key of its uv cache.
    - wasi-sdk and wasmtime are pinned by version and sha256 in `.github/actions/wasi-sdk` and cached under a key of their sha256, saved by `develop`.
- **The cache is pruned on `develop`.** A cache is restored by its key, or by its key without the last hash (the hash of `Cargo.lock`, of the uv dependency files, the sha256 of a download), which takes the newest entry. An entry with an older hash than another entry of the same ref is therefore only restored by a pull request behind `develop`, and a lock change leaves a whole set of them, which GitHub keeps until the cache is full and then evicts by last use, fresh entries of `develop` included. The job `prune-caches` deletes these entries and those unused for three days, keeps every entry created or used since the start of the oldest run of `develop` in progress, and lists what it deleted in the run summary. `uv run scripts/prune_caches.py --caches caches.json --run-started <time>` shows what it would delete from a saved listing of `GET /repos/{repo}/actions/caches`. A failure of the job does not fail the run, since `publish` waits for the run.

## The crates on crates.io

Fifteen crates of the workspace are published on [crates.io](https://crates.io/search?q=sbmlsim-), so a project depends on them as on any crate instead of on a git tag: the SBML reader `sbmlsim-sbml`; the model and its code, `sbmlsim-abi`, `sbmlsim-ir`, `sbmlsim-codegen`, `sbmlsim-c` and the engine `sbmlsim-engine`, with what they build on, `sbmlsim-mathlib`, `sbmlsim-sensitivity`, `sbmlsim-structural`, `sbmlsim-units`, `sbmlsim-sparse-lu` and `sbmlsim-csolvers`; and the lossless document, its reader and the equations, `sbmlsim-document`, `sbmlsim-reader` and `sbmlsim-ode`. A git dependency is no substitute: cargo clones the repository with its submodules, which fails on windows over the length of a path inside SUNDIALS, and a project cannot take one crate from crates.io and another from git, since the crates they share would be compiled twice as different crates.

A crate is published when its manifest does not say `publish = false`, and then it must hold on its own:

- **Its files are in its directory.** `include` of its manifest lists what is packed: its sources and what they include or compile, without its tests, which read the test data of the workspace. `sbmlsim-csolvers` packs the sources of SUNDIALS it compiles, which is why the submodule is `crates/csolvers/sundials`, and the crates which carry code of others pack its license (`sundials/LICENSE` and `sundials/NOTICE`, `crates/sparse-lu/LICENSE-AMD`, `crates/sensitivity/data/LICENSE-joe-kuo`, `crates/mathlib/LICENSE-*`), whose texts `THIRD_PARTY.md` repeats and a test of the crate compares.
- **Its dependencies are published.** A dependency on a crate of the workspace is the entry of `[workspace.dependencies]` (`sbmlsim-abi.workspace = true`), which carries the path and the version of the workspace, exactly (`=x.y.z`): the crates are released together and promise each other nothing across versions. A dev-dependency names the path alone, which cargo leaves out of the uploaded manifest, so a test may use a crate which is not published. `roxmltree` is the release of crates.io for a dependent, the vendored `third_party/roxmltree` in the workspace: the published crates use only what both have, and the extension of the vendored one (`roxmltree::Generated`) is for `sbmlsim-sbmlutils`, which is not published. Neither patch of `[patch.crates-io]` reaches a dependent, and no published crate needs one.
- **It builds without the workspace.** `sbmlsim-csolvers` (and so `sbmlsim-engine` and `sbmlsim-c`) needs a C compiler, and the clang of wasi-sdk (`WASI_SDK_PATH`) for `wasm32-wasip1`; docs.rs builds their documentation for its own target only (`[package.metadata.docs.rs]`).

`scripts/publish_crates.py` reads the published crates and the order of their dependencies from `cargo metadata` and refuses a crate which depends on one which is not published:

```bash
python3 scripts/publish_crates.py --list      # the crates in the order they are published
python3 scripts/publish_crates.py --package   # pack them all and compile each outside the workspace, as a dependent builds it
python3 scripts/publish_crates.py --dry-run   # what a publication would do, nothing is uploaded
python3 scripts/publish_crates.py             # publish
```

The job `lint` of `ci.yml` runs `--package` in every pull request, and the job `crates` of `publish.yml` publishes with a release: every crate whose version crates.io does not have, one after the other, waiting for the index after each. A run which failed half way is run again.

A crate is published by its [trusted publisher](https://crates.io/docs/trusted-publishing) (this repository, the workflow `publish.yml`, no environment), which can only be configured for a crate which exists. So a new crate is published once by hand, on a checkout of the released commit with its submodule and with a token of an owner in `CARGO_REGISTRY_TOKEN` (or after `cargo login`), and its trusted publisher is configured on crates.io right after; a release whose tag comes before that fails in the job `crates`, and is run again once the publisher exists:

```bash
git submodule update --init
python3 scripts/publish_crates.py --dry-run
python3 scripts/publish_crates.py
```

To publish another crate: remove `publish = false`, give its manifest `repository`, `description`, `readme` and `include`, add it to `[workspace.dependencies]` and take its dependencies on crates of the workspace from there, and write its `README.md`. `--package` then says what is missing.

## Portable SBML authoring packages

The `sbmlutils-core/` directory is a separate Cargo workspace with its own distribution version. The Rust implementation in `crates/sbmlutils` belongs to the simulation workspace. Both Python wheels register their functions using the same binding code. For a simulation version bump refresh `sbmlutils-core/Cargo.lock` with `cargo check --manifest-path sbmlutils-core/Cargo.toml` as well. The lock includes the versions of the four shared path dependencies.

To prepare a portable release, update the version in `sbmlutils-core/Cargo.toml` and `sbmlutils-core/js/package.json`, refresh both Cargo locks, and write `sbmlutils-core/release-notes/X.Y.Z.md`. Run `python scripts/release.py` from `sbmlutils-core/`. The SBML authoring workflow also builds the distributions on Linux, verifies the extracted source distribution, wheel, CLI and npm package and archives them with checksums. The simulation `vX.Y.Z` release workflow only publishes the simulator. The portable build does not upload to registries.
