# /// script
# requires-python = ">=3.14,<3.15"
# dependencies = []
# ///
r"""Measure the benchmark of the page Benchmarks: every host of sbmlsim-core and roadrunner.

    uv run scripts/prepare_model.py --bench bench/sbmlsim.toml
    uv run scripts/bench_hosts.py --cli target/release/sbmlsim-core \
        --export-cli target/browser/release/sbmlsim-core --tree . --out target/bench/sb
    uv run scripts/bench_figure.py target/bench/sb     # the data, the page and the figures

Every model of `bench/sbmlsim.toml` of the checkout `--tree` is simulated once per timed run
with every linear solver, the large models (`SPARSE_ONLY`) with the sparse one alone, on

- **native**: `sbmlsim-core bench` of `--cli`, the engine with the selected model backend (JIT by default).
- **node** and **chrome**: `engine.wasm` of `--runtime` (the npm package of the version of
  `--cli` by default, the runtime a page loads) in Node (`js/bench.mjs`) and in headless Chrome
  (`bench/web/`, in a cross-origin isolated module worker), with the `model.wasm` and the
  requests which `--export-cli` (a build with the feature `browser`) exports;
- **roadrunner**: `scripts/roadrunner_reference.py` with the libroadrunner of its environment,
  dense and KLU.

The engine runs with its analytic Jacobian, roadrunner with its difference quotients. Every host
takes `--rounds` interleaved rounds of `--reps` timed simulations after `--warmups` untimed ones
per configuration; a round gives the median of its timed simulations, and the page draws the
median and the spread of those round medians. Native, Node and roadrunner are pinned to one CPU
(`--cpu`, a performance core), Chrome and its server to `--browser-cpus`.

The run writes `<out>-<host>.json` per host and `<out>-measured.json`, the record of the run
(`scripts/provenance.py`: the version of `--cli`, the commit of `--tree`, the date, the machine,
the load sampled every 30 s with `uptime` before and after, and the versions of roadrunner,
Node and Chrome), which `scripts/bench_figure.py` writes into `bench/hosts.json`. The machine
must be quiet: a load average of other work inflates the cells by a factor.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))

import provenance

ROOT = Path(__file__).resolve().parent.parent

#: The models measured with the sparse solver alone: a dense factorization of the 919 states
#: of the perfusion takes seconds per simulation, which no simulator would pick.
SPARSE_ONLY: tuple[str, ...] = ("perfusion", "chen", "mp_flat")

#: The files of the runtime the JavaScript hosts load.
RUNTIME_FILES: tuple[str, ...] = ("engine.wasm", "mathlib.wasm")


def log(line: str) -> None:
    """Print a line of the progress of the run.

    Args:
        line: The line.
    """
    print(f"[{time.strftime('%H:%M:%S')}] {line}", file=sys.stderr, flush=True)


def run(command: list[str], **kwargs: Any) -> None:
    """Run a command of the measurement, which must succeed.

    Args:
        command: The command.
        **kwargs: The arguments of `subprocess.run`.
    """
    log(" ".join(command))
    subprocess.run(command, check=True, **kwargs)


def merge(parts: list[Path], out: Path) -> None:
    """Merge the JSON files of the runs of one host into one file of its models.

    Args:
        parts: The files, each with the list `models`.
        out: The merged file, the first file with the models of all of them.
    """
    payloads = [json.loads(p.read_text(encoding="utf-8")) for p in parts]
    merged = payloads[0]
    merged["models"] = [m for p in payloads for m in p["models"]]
    out.write_text(json.dumps(merged, indent=1) + "\n", encoding="utf-8")


def npm_runtime(version: str, scratch: Path) -> tuple[Path, str]:
    """The runtime of the npm package of a version.

    Args:
        version: The version of sbmlsim-core.
        scratch: A directory to unpack the package into.

    Returns:
        The directory with `engine.wasm` and `mathlib.wasm`, and its origin.
    """
    run(["npm", "pack", "-q", f"sbmlsim-core@{version}"], cwd=scratch)
    with tarfile.open(scratch / f"sbmlsim-core-{version}.tgz") as archive:
        archive.extractall(scratch, filter="data")
    return scratch / "package" / "runtime", f"npm sbmlsim-core@{version}"


def place_runtime(runtime: Path, tree: Path) -> None:
    """Put the runtime where the page of Chrome loads it, `js/runtime/` of the checkout.

    Args:
        runtime: The directory of the runtime.
        tree: The checkout the page is served from.

    Raises:
        SystemExit: The checkout has another runtime there, which is not overwritten.
    """
    target = tree / "js" / "runtime"
    target.mkdir(parents=True, exist_ok=True)
    for name in RUNTIME_FILES:
        source, placed = runtime / name, target / name
        if placed.exists() and placed.read_bytes() != source.read_bytes():
            raise SystemExit(f"{placed} is another runtime; move it aside for the run")
        shutil.copyfile(source, placed)


def sha256(path: Path) -> str:
    """The digest of a file.

    Args:
        path: The file.

    Returns:
        Its sha256, hexadecimal.
    """
    return hashlib.sha256(path.read_bytes()).hexdigest()


def chrome(
    arguments: argparse.Namespace, export: Path, out: Path, scratch: Path
) -> None:
    """Run the benchmark in headless Chrome.

    Args:
        arguments: The arguments of the run.
        export: The export, inside the checkout which is served.
        out: The result.
        scratch: A directory for the profile of Chrome.

    Raises:
        SystemExit: Chrome posted no result within `--chrome-timeout` seconds.
    """
    tree: Path = arguments.tree
    pin = ["taskset", "-c", arguments.browser_cpus]
    server = subprocess.Popen(
        [
            *pin,
            "node",
            str(tree / "bench/web/serve.mjs"),
            str(out),
            "--port",
            str(arguments.port),
        ]
    )
    query = (
        f"export=/{export.relative_to(tree)}&rounds={arguments.rounds}"
        f"&warmups={arguments.warmups}&reps={arguments.reps}"
    )
    url = f"http://localhost:{arguments.port}/bench/web/index.html?{query}"
    log(f"chrome {url}")
    browser = subprocess.Popen(
        [
            *pin,
            arguments.chrome,
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            f"--user-data-dir={scratch / 'chrome'}",
            url,
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        server.wait(timeout=arguments.chrome_timeout)
    except subprocess.TimeoutExpired:
        server.kill()
        raise SystemExit(
            f"Chrome posted no result in {arguments.chrome_timeout} s"
        ) from None
    finally:
        browser.terminate()
        browser.wait()
    if not out.exists():
        raise SystemExit(f"Chrome wrote no {out}")


def version_of(command: list[str], pattern: str) -> str:
    """The version a tool prints.

    Args:
        command: The command which prints it.
        pattern: The regular expression of the version, its first group.

    Returns:
        The version.

    Raises:
        SystemExit: The output has no version.
    """
    out = subprocess.run(command, check=True, capture_output=True, text=True).stdout
    match = re.search(pattern, out)
    if match is None:
        raise SystemExit(f"{' '.join(command)} printed no version: {out!r}")
    return match.group(1)


def measure(arguments: argparse.Namespace, scratch: Path) -> dict[str, Any]:
    """Run every host and write its file.

    Args:
        arguments: The arguments of the run.
        scratch: A directory for the files of the run which are not kept.

    Returns:
        The versions of the tools and the settings of the run, for its record.
    """
    tree: Path = arguments.tree
    prefix: Path = arguments.out
    prefix.parent.mkdir(parents=True, exist_ok=True)
    models_file = tree / "bench" / arguments.suite
    models = list(tomllib.loads(models_file.read_text(encoding="utf-8"))["models"])
    if arguments.models:
        models = [m for m in models if m in arguments.models.split(",")]
    groups = [
        (name, ",".join(group), solvers)
        for name, group, solvers in (
            ("small", [m for m in models if m not in SPARSE_ONLY], "dense,sparse"),
            ("large", [m for m in models if m in SPARSE_ONLY], "sparse"),
        )
        if group
    ]
    timing = ["--rounds", str(arguments.rounds), "--warmups", str(arguments.warmups)]
    timing += ["--reps", str(arguments.reps)]
    cpu = ["taskset", "-c", arguments.cpu]
    exports = {
        name: tree / "target" / "bench" / f"{prefix.name}-export-{name}"
        for name, _, _ in groups
    }
    parts: dict[str, list[Path]] = {
        h: [] for h in ("native", "node", "chrome", "roadrunner")
    }

    # the models and requests of the JavaScript hosts: an export is written while the export
    # build measures one short round, which is not kept
    for name, only, solvers in groups:
        shutil.rmtree(exports[name], ignore_errors=True)
        run(
            [
                str(arguments.export_cli),
                "bench",
                str(models_file),
                "--only",
                only,
                "--solvers",
                solvers,
                "--jacobians",
                "analytic",
                "--rounds",
                "1",
                "--warmups",
                "0",
                "--reps",
                "1",
                "--compile-reps",
                "1",
                "--export",
                str(exports[name]),
            ],
            stdout=subprocess.DEVNULL,
        )
    for name, only, solvers in groups:
        part = prefix.with_name(f"{prefix.name}-native-{name}.json")
        run(
            [
                *cpu,
                str(arguments.cli),
                "bench",
                "--native-backend",
                arguments.native_backend,
                str(models_file),
                "--only",
                only,
                "--solvers",
                solvers,
                "--jacobians",
                "analytic",
                *timing,
                "--compile-reps",
                "1",
                "--json",
                str(part),
            ]
        )
        parts["native"].append(part)
    env = {"SBMLSIM_CORE_RUNTIME": str(arguments.runtime)}
    for name, _, _ in groups:
        part = prefix.with_name(f"{prefix.name}-node-{name}.json")
        run(
            [
                *cpu,
                "node",
                str(tree / "js" / "bench.mjs"),
                str(exports[name]),
                "--json",
                str(part),
                *timing,
            ],
            env={**os.environ, **env},
        )
        parts["node"].append(part)
    place_runtime(arguments.runtime, tree)
    for name, _, _ in groups:
        part = prefix.with_name(f"{prefix.name}-chrome-{name}.json")
        chrome(arguments, exports[name], part, scratch)
        parts["chrome"].append(part)
    runner = (
        [arguments.roadrunner_python]
        if arguments.roadrunner_python
        else ["uv", "run", "-q"]
    )
    for name, only, solvers in groups:
        part = prefix.with_name(f"{prefix.name}-roadrunner-{name}.json")
        run(
            [
                *runner,
                str(ROOT / "scripts" / "roadrunner_reference.py"),
                str(models_file),
                "--only",
                only,
                *timing,
                "--cpu",
                arguments.cpu,
                "--solvers",
                "dense,klu" if "dense" in solvers else "klu",
                "--export",
                str(exports[name]),
                "--cli",
                str(arguments.cli),
                "--json",
                str(part),
            ]
        )
        parts["roadrunner"].append(part)
    for host, files in parts.items():
        merge(files, prefix.with_name(f"{prefix.name}-{host}.json"))

    chrome_result = json.loads(
        prefix.with_name(f"{prefix.name}-chrome.json").read_text(encoding="utf-8")
    )
    roadrunner = json.loads(
        prefix.with_name(f"{prefix.name}-roadrunner.json").read_text(encoding="utf-8")
    )
    return {
        "tools": {
            "roadrunner": roadrunner["roadrunner"],
            "libroadrunner": roadrunner["libroadrunner"],
            "python": roadrunner["python"],
            "numpy": roadrunner["numpy"],
            "node": version_of(["node", "--version"], r"v(\S+)"),
            # the user agent of Chrome carries the major version alone
            "chrome": version_of([arguments.chrome, "--version"], r"(\d+(?:\.\d+)+)"),
        },
        "suite": arguments.suite,
        "native_backend": arguments.native_backend,
        "runtime": {
            "origin": arguments.runtime_origin,
            "engine_sha256": sha256(arguments.runtime / "engine.wasm"),
            "mathlib_sha256": sha256(arguments.runtime / "mathlib.wasm"),
        },
        "pinning": {"cpu": arguments.cpu, "browser_cpus": arguments.browser_cpus},
        "rounds": arguments.rounds,
        "warmups": arguments.warmups,
        "reps": arguments.reps,
        "cross_origin_isolated": chrome_result.get("cross_origin_isolated"),
    }


def main() -> int:
    """Run the command line tool.

    Returns:
        The exit code, 0.
    """
    parser = argparse.ArgumentParser(
        description=__doc__.splitlines()[0],
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "--cli",
        type=Path,
        default=ROOT / "target" / "release" / "sbmlsim-core",
        help="the command line whose native engine is measured",
    )
    parser.add_argument(
        "--export-cli",
        type=Path,
        help="a build of the same checkout with the feature `browser`, for the export of the "
        "models of the JavaScript hosts (default --cli)",
    )
    parser.add_argument(
        "--tree", type=Path, default=ROOT, help="the checkout the builds were made from"
    )
    parser.add_argument(
        "--runtime",
        default="npm",
        help="the directory of engine.wasm and mathlib.wasm of Node and Chrome, or `npm` for "
        "the npm package of the version of --cli",
    )
    parser.add_argument("--out", type=Path, default=ROOT / "target" / "bench" / "sb")
    parser.add_argument(
        "--suite", choices=("sbmlsim.toml", "models.toml"), default="sbmlsim.toml"
    )
    parser.add_argument("--native-backend", choices=("jit", "c"), default="jit")
    parser.add_argument(
        "--roadrunner-python",
        help="Python with NumPy and libroadrunner installed (default: uv run)",
    )
    parser.add_argument("--models", help="only these models (comma separated)")
    parser.add_argument("--rounds", type=int, default=11)
    parser.add_argument("--warmups", type=int, default=3)
    parser.add_argument("--reps", type=int, default=20)
    parser.add_argument(
        "--cpu", default="2", help="the CPU of native, Node and roadrunner"
    )
    parser.add_argument("--browser-cpus", default="4-15", help="the CPUs of Chrome")
    parser.add_argument("--chrome", default="google-chrome")
    parser.add_argument("--port", type=int, default=8771)
    parser.add_argument("--chrome-timeout", type=float, default=3600.0)
    parser.add_argument("--allow-dirty", action="store_true")
    arguments = parser.parse_args()
    arguments.tree = arguments.tree.resolve()
    arguments.cli = arguments.cli.resolve()
    arguments.export_cli = (arguments.export_cli or arguments.cli).resolve()
    arguments.out = arguments.out.resolve()

    build = provenance.build_of(
        arguments.cli, arguments.tree, allow_dirty=arguments.allow_dirty
    )
    if provenance.cli_version(arguments.export_cli) != build["sbmlsim_core_version"]:
        raise SystemExit(
            f"{arguments.export_cli} is not {build['sbmlsim_core_version']}"
        )
    with tempfile.TemporaryDirectory(prefix="bench-hosts-") as name:
        scratch = Path(name)
        if arguments.runtime == "npm":
            arguments.runtime, arguments.runtime_origin = npm_runtime(
                build["sbmlsim_core_version"], scratch
            )
        else:
            arguments.runtime = Path(arguments.runtime).resolve()
            arguments.runtime_origin = str(arguments.runtime)
        started = provenance.now()
        with provenance.LoadLog() as load:
            run_record = measure(arguments, scratch)
    record = {**provenance.record(build, load, started), **run_record}
    if "SLURM_JOB_ID" in os.environ:
        record["slurm_job_id"] = os.environ["SLURM_JOB_ID"]
    out = arguments.out.with_name(f"{arguments.out.name}-measured.json")
    out.write_text(json.dumps(record, indent=1) + "\n", encoding="utf-8")
    log(
        f"wrote {out}: load average {provenance.load_range(record)} "
        f"({load.before} / {load.after})"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
