# /// script
# requires-python = ">=3.14"
# dependencies = [
#     "sbmlsim>=0.53.0",
#     "libroadrunner",
#     "python-libsbml",
#     "pyyaml",
# ]
#
# [tool.uv.sources]
# libroadrunner = { index = "roadrunner-dev" }
#
# [[tool.uv.index]]
# name = "roadrunner-dev"
# url = "https://matthiaskoenig.github.io/roadrunner-wheels/simple/"
# explicit = true
# ///
"""The problems of the PEtab benchmark collection for the tests of `crates/petab`.

    uv run scripts/petab_benchmark.py download
    uv run scripts/petab_benchmark.py index

Downloads the pinned commit of the PEtab benchmark collection (`COMMIT`, the `BENCHMARK_COMMIT`
of sbmlsim) with the log-likelihoods of AMICI and writes every problem in PEtab v2 into
`~/.cache/sbmlsim/petab-benchmark/<commit>/v2` (`SBMLSIM_BENCHMARK_PATH` names another
directory), where `crates/petab/tests/benchmark.rs` reads them. The download is the one of
sbmlsim, `sbmlsim.fit.petab_v2.benchmark.BenchmarkCollection.load`, into the cache sbmlsim uses
as well: the collection has every problem in PEtab v1, which is converted with
`petab.v2.petab1to2` of python together with the simulations of the collection, and a problem
which is in the cache already is not converted again.

`index` writes the problems of the downloaded collection into the index of the PEtab
dashboard, `apps/petab-dashboard/benchmark/index.json`, which is committed: every problem with
its description (`metadata.yaml` of the collection), the publications its SBML is described by,
the counts of its tables, the size of its model, the log-likelihood of AMICI at its nominal
values and its outcome in `crates/petab/tests/benchmark.rs` (`tests/data/benchmark_baseline.json`
and the excluded problems). A problem the collection has in PEtab v2 is read from GitHub by the
dashboard, a converted one from the copy `npm run assets` takes out of the download.
"""

import argparse
import json
import sys
from pathlib import Path

import libsbml
import yaml
from sbmlsim.fit.petab_v2.benchmark import (
    BENCHMARK_COMMIT,
    EXCLUDED_PROBLEMS,
    BenchmarkCollection,
)

#: the commit of the collection the tests of `crates/petab` compare with
COMMIT = "c44d5ede9bf979db5aa8ae4e94fc31fba9776675"


def download() -> int:
    """Download and convert the collection, once."""
    if BENCHMARK_COMMIT != COMMIT:
        print(
            f"error: the installed sbmlsim pins the collection at {BENCHMARK_COMMIT}, the "
            f"tests at {COMMIT}: update COMMIT here and in crates/petab/tests/benchmark.rs "
            "with the baseline deliberately",
            file=sys.stderr,
        )
        return 1
    collection = BenchmarkCollection.load(COMMIT)
    names = collection.problem_names()
    converted = [n for n in names if collection.problem(n).v2_dir.is_dir()]
    print(
        f"the PEtab benchmark collection {COMMIT} is in {collection.path}: "
        f"{len(converted)} of {len(names)} problems in PEtab v2"
    )
    return 0


#: the repository of the collection, which moved from Benchmarking-Initiative/Benchmark-Models-PEtab
REPOSITORY = "PEtab-dev/petab-benchmark-problems"

ROOT = Path(__file__).resolve().parent.parent
#: the index of the PEtab dashboard
INDEX = ROOT / "apps" / "petab-dashboard" / "benchmark" / "index.json"
#: the outcomes of the problems in `crates/petab/tests/benchmark.rs`
BASELINE = ROOT / "crates" / "petab" / "tests" / "data" / "benchmark_baseline.json"

#: the file of the simulations of the collection, which the dashboard does not read
SIMULATIONS = "simulations.tsv"


def _rows(path: Path) -> list[dict[str, str]]:
    """Read the rows of a table of PEtab as dictionaries of their cells."""
    if not path.is_file():
        return []
    lines = path.read_text(encoding="utf-8").splitlines()
    if not lines:
        return []
    columns = lines[0].split("\t")
    return [
        dict(zip(columns, line.split("\t"), strict=False))
        for line in lines[1:]
        if line.strip()
    ]


def _files(problem: dict, kind: str) -> list[str]:
    """Get the files of a kind of table which the YAML of a problem names."""
    return list(problem.get(f"{kind}_files") or [])


def _table(directory: Path, problem: dict, kind: str) -> list[dict[str, str]]:
    """Read the rows of every file of a kind of table of a problem."""
    return [row for f in _files(problem, kind) for row in _rows(directory / f)]


def _distinct(rows: list[dict[str, str]], column: str) -> int:
    """Count the distinct ids of a column."""
    return len({row[column] for row in rows if row.get(column)})


def _model(path: Path) -> tuple[dict[str, int], list[str]]:
    """Get the size of a SBML model and the publications it is described by."""
    document = libsbml.readSBMLFromFile(str(path))
    model = document.getModel()
    size = {
        "species": model.getNumSpecies(),
        "reactions": model.getNumReactions(),
        "compartments": model.getNumCompartments(),
        "parameters": model.getNumParameters(),
        "events": model.getNumEvents(),
    }
    references = []
    for k in range(model.getNumCVTerms()):
        term = model.getCVTerm(k)
        if term.getBiologicalQualifierType() != libsbml.BQB_IS_DESCRIBED_BY:
            continue
        resources = term.getResources()
        references += [
            resources.getValue(i) for i in range(resources.getNumAttributes())
        ]
    return size, references


def _sum(sizes: list[dict[str, int]]) -> dict[str, int]:
    """Add the sizes of the models of a problem."""
    keys = ["species", "reactions", "compartments", "parameters", "events"]
    return {key: sum(size[key] for size in sizes) for key in keys}


def _outcome(name: str, baseline: dict) -> dict[str, str]:
    """Get the outcome of a problem in the test of the collection in Rust."""
    if name in EXCLUDED_PROBLEMS:
        return {"status": "excluded", "reason": EXCLUDED_PROBLEMS[name]}
    failure = baseline["expected_failures"].get(name)
    if failure is None:
        return {"status": "pass"}
    return {"status": failure["status"], "reason": failure["reason"]}


def _entry(collection: BenchmarkCollection, name: str, baseline: dict, amici: dict):
    """Describe a problem of the collection for the index of the dashboard."""
    problem = collection.problem(name)
    metadata = yaml.safe_load((problem.source_dir / "metadata.yaml").read_text())
    entry: dict = {
        "id": name,
        "description": (metadata or {}).get("short_description", ""),
    }
    directory = problem.v2_dir
    if directory.is_dir():
        entry["encoding"] = "collection" if problem.native else "converted"
        spec = yaml.safe_load((directory / "problem.yaml").read_text())
        files = sorted(
            f.name for f in directory.iterdir() if f.is_file() and f.name != SIMULATIONS
        )
        entry["files"] = [
            {"name": f, "bytes": (directory / f).stat().st_size} for f in files
        ]
        parameters = _table(directory, spec, "parameter")
        estimated = sum(
            1 for row in parameters if row.get("estimate", "").lower() == "true"
        )
        entry["counts"] = {
            "observables": len(_table(directory, spec, "observable")),
            "experiments": _distinct(
                _table(directory, spec, "experiment"), "experimentId"
            ),
            "conditions": _distinct(
                _table(directory, spec, "condition"), "conditionId"
            ),
            "measurements": len(_table(directory, spec, "measurement")),
            "estimated": estimated,
            "fixed": len(parameters) - estimated,
        }
        models = [
            directory / model["location"]
            for model in (spec.get("model_files") or {}).values()
        ]
    else:
        # a problem which is not converted: its model in PEtab v1
        entry["encoding"] = None
        spec = yaml.safe_load((problem.source_dir / "v1" / "problem.yaml").read_text())
        models = [
            problem.source_dir / "v1" / model
            for group in spec.get("problems", [])
            for model in group.get("sbml_files", [])
        ]
    described = [_model(model) for model in models]
    entry["model"] = _sum([size for size, _ in described])
    entry["references"] = list(
        dict.fromkeys(uri for _, uris in described for uri in uris)
    )
    llh = (amici.get(name) or {}).get("llh")
    entry["reference"] = (
        None
        if llh is None
        else {"kind": "nominal", "llh": round(llh, 4), "by": "AMICI"}
    )
    entry.update(_outcome(name, baseline))
    return entry


def index() -> int:
    """Write the index of the collection for the PEtab dashboard."""
    collection = BenchmarkCollection.cached(COMMIT)
    if collection is None:
        print(
            "error: the collection is not downloaded: run "
            "'uv run scripts/petab_benchmark.py download' first",
            file=sys.stderr,
        )
        return 1
    baseline = json.loads(BASELINE.read_text())
    if baseline["suite_commit"] != COMMIT:
        print(f"error: {BASELINE} is of another commit", file=sys.stderr)
        return 1
    amici = yaml.safe_load((collection.path / "amici.yaml").read_text()) or {}
    names = collection.problem_names(excluded=True)
    payload = {
        "generator": "uv run scripts/petab_benchmark.py index",
        "repository": REPOSITORY,
        "commit": COMMIT,
        "license": "BSD-3-Clause",
        "problems": [_entry(collection, name, baseline, amici) for name in names],
    }
    INDEX.parent.mkdir(parents=True, exist_ok=True)
    INDEX.write_text(json.dumps(payload, indent=1, ensure_ascii=False) + "\n")
    opened = sum(1 for entry in payload["problems"] if entry["encoding"])
    print(f"wrote {len(names)} problems ({opened} in PEtab v2) to {INDEX}")
    return 0


def main() -> int:
    """Run the command line."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("command", choices=["download", "index"])
    command = parser.parse_args().command
    return download() if command == "download" else index()


if __name__ == "__main__":
    sys.exit(main())
