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
    | `Cargo.toml` (`[workspace.package]`) and `Cargo.lock`, which `cargo` refreshes | job `check` of `publish.yml`, against the tag |
    | `js/package.json` and the two entries of `js/package-lock.json` | job `check` of `publish.yml`, against the tag |
    | `CORE_VERSION` of `js/panels.mjs` | `js/prepack.mjs` at `npm pack`, which runs only while the tag publishes |
    | `compiler` of `testdata/golden/model.json` | `cargo test --all-features -p sbmlsim-host`, job `test-host` of `ci.yml` |
    | header and `CORE_VERSION` of `python/sbmlsim_core/web/sbmlsim-core.js`, the inline build of the JavaScript host | `python/tests/test_web.py`, job `wheel (linux-x86_64)` of `ci.yml` |
    | the examples: the CDN URLs of `js/README.md` and `docs/javascript.md`, the compiler of `docs/simulating.md`, the four `tag = "vX.Y.Z"` git dependencies and the `sbmlsim-sbml = "x.y"` requirement of `docs/rust.md` | nothing |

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

    A release is four things, all made by the tag: the python package on PyPI, the package on npm, the SBML reader `sbmlsim-sbml` on crates.io (the one crate of the workspace there, published by the job `crates` through the trusted publisher of the crate, this repository and `publish.yml`; the job `lint` of `ci.yml` packages it in every pull request), and the GitHub release `sbmlsim-core x.y.z` with the body of `release-notes/x.y.z.md`. The job `github_release` makes the last one only once the three registries carry the version. Nothing of a release is made by hand.

8. Bump the live demo of the documentation, which is vendored from the published npm package and so can only follow the tag: set `NPM_VERSION` of `scripts/demo_assets.py` to the new version, run `uv run scripts/demo_assets.py`, check with `uv run scripts/demo_assets.py --check`, and take `docs/demo/` through a pull request of its own. The page compiles its model with the vendored `compiler.wasm`, so the demo needs no local build. Nothing checks this step either: a demo left behind keeps running the engine of the previous release.
9. Publish `sbmlsim-sbml` to crates.io by hand (see [The crate on crates.io](#the-crate-on-cratesio)). It versions with the workspace, and `docs/rust.md` names the release as its requirement, so a release which skips this step leaves that example unresolvable.

### Dry run

`publish.yml` runs without publishing for a commit of `develop`: everything up to the publication (the version and release notes of the commit, the run of `ci.yml` of its push, its wheels and the JavaScript tests against its runtime), without the jobs `npm`, `pypi` and `github_release`.

```bash
gh workflow run publish.yml --ref develop -f sha=<commit of develop>
```

## Continuous integration

`.github/workflows/ci.yml` runs on every pull request and every push to `develop`; `docs.yml` builds the documentation next to it, and `slow.yml` runs the long tests every night.

| Job | What it runs |
| --- | --- |
| `lint` | `cargo fmt`, `cargo check` and `cargo clippy` of every target and feature, and that the python extension has no WebAssembly engine among its dependencies |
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

## The crate on crates.io

`sbmlsim-sbml`, the SBML reader, is the one crate of the workspace published on [crates.io](https://crates.io/crates/sbmlsim-sbml). It holds only its own sources and depends on two published crates, while the rest of the workspace builds `engine.wasm` and the solvers from files outside the crate directories. A git dependency is no substitute: cargo clones the repository with its submodules, which fails on windows over the length of a path inside `third_party/sundials`.

The crate versions with the workspace, so a release publishes the version of its tag:

```bash
cargo package -p sbmlsim-sbml   # pack and compile outside the workspace, as a dependent sees it
cargo publish -p sbmlsim-sbml
```

The publication is not automated yet, since [trusted publishing](https://crates.io/docs/trusted-publishing) can only be configured for a crate which exists. Once it is set up, the publication belongs in `publish.yml` next to PyPI and npm.

## Portable SBML authoring packages

The `sbmlutils-core/` directory is a separate Cargo workspace with its own distribution version. The Rust implementation in `crates/sbmlutils` belongs to the simulation workspace. Both Python wheels register their functions using the same binding code. For a simulation version bump refresh `sbmlutils-core/Cargo.lock` with `cargo check --manifest-path sbmlutils-core/Cargo.toml` as well. The lock includes the versions of the four shared path dependencies.

To prepare a portable release, update the version in `sbmlutils-core/Cargo.toml` and `sbmlutils-core/js/package.json`, refresh both Cargo locks, and write `sbmlutils-core/release-notes/X.Y.Z.md`. Run `python scripts/release.py` from `sbmlutils-core/`. The SBML authoring workflow also builds the distributions on Linux, verifies the extracted source distribution, wheel, CLI and npm package and archives them with checksums. The simulation `vX.Y.Z` release workflow only publishes the simulator. The portable build does not upload to registries.
