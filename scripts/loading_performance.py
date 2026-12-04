"""Measure runtime startup, portable compilation, model loading and fit setup.

Run this script with each build of the Python package and compare its JSON output.
Set CPU affinity before launching Python to apply the same affinity to each process.
"""

import argparse
import gc
import hashlib
import inspect
import json
import statistics
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import sbmlsim_core as core


def _samples(count, make, check):
    durations = []
    for index in range(count):
        gc.collect()
        start = time.perf_counter_ns()
        item = make(index)
        durations.append((time.perf_counter_ns() - start) / 1e6)
        check(item)
        del item
    return durations


def _runtime_ms(mode, directory):
    start = time.perf_counter_ns()
    runtime = (
        core.Runtime(cache=False)
        if mode == "disabled"
        else core.Runtime(cache_dir=directory)
    )
    elapsed = (time.perf_counter_ns() - start) / 1e6
    assert (runtime.cache_dir is None) == (mode == "disabled")
    return elapsed


def _fresh_runtime(mode, directory):
    return float(
        subprocess.check_output(
            [sys.executable, __file__, "--construct", mode, "--cache", str(directory)],
            text=True,
        )
    )


def _decays(count):
    parameters = "".join(
        f'<parameter id="x{i}" value="1" constant="false"/>' for i in range(count)
    )
    rules = "".join(
        f'<rateRule variable="x{i}"><math xmlns="http://www.w3.org/1998/Math/MathML">'
        f"<apply><minus/><ci>x{i}</ci></apply></math></rateRule>"
        for i in range(count)
    )
    return (
        '<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">'
        f'<model id="decays"><listOfParameters>{parameters}</listOfParameters>'
        f"<listOfRules>{rules}</listOfRules></model></sbml>"
    )


def _model_samples(runtime, sbml, directory, count):
    compiled = core.compile_sbml(sbml)
    wasm, description = compiled.wasm, compiled.description

    def check_compiled(item):
        assert item.wasm == wasm
        assert item.description == description

    results = {
        "compile": _samples(count, lambda _: core.compile_sbml(sbml), check_compiled),
    }
    if "cache_dir" in inspect.signature(core.compile_sbml).parameters:

        def cached(index):
            return core.compile_sbml(sbml, cache_dir=directory / str(index))

        results["artifact_miss"] = _samples(count, cached, check_compiled)
        results["artifact_hit"] = _samples(count, cached, check_compiled)

    # Prime Wasmtime's machine-code cache outside the timed loads.
    def initial_values(model):
        return {
            key: struct.pack("<d", value)
            for key, value in model.initial_values().items()
        }

    expected = initial_values(runtime.load(wasm, description))

    def check_loaded(item):
        assert initial_values(item) == expected

    # Include access to both properties in the legacy end-to-end Python path.
    results["legacy"] = _samples(
        count, lambda _: runtime.load(compiled.wasm, compiled.description), check_loaded
    )
    if hasattr(runtime, "load_compiled"):
        results["direct"] = _samples(
            count, lambda _: runtime.load_compiled(compiled), check_loaded
        )
    return results


def _fit_samples(model, simulation, conditions, count):
    fit = {
        "contract": "fit/1",
        "parameters": [{"id": "k", "start": 0.5, "lower": 0.1, "upper": 1.0}],
        "conditions": [
            {"id": f"c{i}", "request": simulation} for i in range(conditions)
        ],
        "curves": [
            {
                "id": f"y{i}",
                "condition": f"c{i}",
                "column": "y",
                "times": [0.0],
                "values": [1.0],
            }
            for i in range(conditions)
        ],
        "jacobian": "difference_quotient",
    }

    def check(problem):
        assert problem.n_residuals == conditions and problem.cost(problem.start) == 0.0

    return _samples(count, lambda _: model.fit_problem(fit, threads=1), check)


def main():
    """Print raw wall-clock samples and their medians in milliseconds."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[1],
        help="repository containing the decay SBML and request fixtures",
    )
    parser.add_argument(
        "--large", type=Path, help="also benchmark an additional SBML file"
    )
    parser.add_argument("--samples", type=int, default=7)
    parser.add_argument(
        "--construct", choices=["disabled", "directory"], help=argparse.SUPPRESS
    )
    parser.add_argument("--cache", type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.construct:
        print(_runtime_ms(args.construct, args.cache))
        return
    if args.samples < 1:
        parser.error("--samples must be positive")

    fixtures = args.root / "crates/host/tests"
    decay = (fixtures / "decay.xml").read_text()
    models = {"decay": decay, "large": _decays(256)}
    if args.large:
        models["additional"] = args.large.read_text()
    results = {}
    with tempfile.TemporaryDirectory() as temp:
        cache = Path(temp)
        results["runtime_disabled"] = [
            _fresh_runtime("disabled", cache) for _ in range(args.samples)
        ]
        for label in ["cold", "warm"]:
            results[f"runtime_{label}"] = [
                _fresh_runtime("directory", cache / str(i)) for i in range(args.samples)
            ]

        runtime = core.Runtime(cache_dir=cache / "loads")
        for name, sbml in models.items():
            timings = _model_samples(runtime, sbml, cache / name, args.samples)
            results.update(
                {f"{name}_{step}": values for step, values in timings.items()}
            )

        compiled = core.compile_sbml(decay)
        model = runtime.load(compiled.wasm, compiled.description)
        simulation = json.loads((fixtures / "decay-model/request.json").read_text())
        simulation.update(end=0.1, output={"uniform": {"steps": 1}})
        for conditions in (1, 64):
            results[f"fit_{conditions}"] = _fit_samples(
                model, simulation, conditions, args.samples
            )
    print(
        json.dumps(
            {
                "units": "ms",
                "python_version": sys.version.split()[0],
                "python_executable": sys.executable,
                "samples": args.samples,
                "sbml_sha256": {
                    name: hashlib.sha256(sbml.encode()).hexdigest()
                    for name, sbml in models.items()
                },
                "raw": results,
                "medians": {
                    key: statistics.median(values) for key, values in results.items()
                },
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
