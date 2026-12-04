"""Compile the solver review fixtures and write jobs for the existing ode_performance driver."""

import argparse
import copy
import hashlib
import json
import subprocess
from pathlib import Path


def _read(path):
    return json.loads(path.read_text())


def _write(path, obj):
    path.write_text(json.dumps(obj, indent=2) + "\n")


def _compile_model(cli, source, directory):
    subprocess.run([cli, "compile", source, "-o", directory], check=True)


def _job(name, directory, request, native):
    return {
        "name": name,
        "directory": directory,
        "request": request,
        "prepared": True,
        "native": native,
    }


def main():
    """Produce baseline and candidate job files with verified root metadata."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline-cli", required=True, type=Path)
    parser.add_argument("--feature-cli", required=True, type=Path)
    parser.add_argument(
        "--models",
        required=True,
        type=Path,
        help="Directory holding repressilator, hctz, midazolam and perfusion XMLs.",
    )
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    args.out.mkdir(exist_ok=True, parents=True)
    here = Path(__file__).parent
    spec = _read(here / "requests.json")
    fixture_jobs = []
    certified_jobs = []
    for name, changes in spec["fixtures"].items():
        source = here / "models" / f"{name}.xml"
        destination = args.out / name
        _compile_model(args.baseline_cli, source, destination)
        request = copy.deepcopy(spec["request"])
        request.update(end=changes["end"], selections=changes["selections"])
        request["settings"].update(changes["settings"])
        feature_directory = name

        # Hold generated model code fixed and vary only the compiler's root
        # certificate. Check both kinds of roots with the new compiler.
        if name in ("independent_root", "dependent_root"):
            generated = args.out / f"{name}_generated"
            _compile_model(args.feature_cli, source, generated)
            section_name = b"sbmlsim.roots"
            # This fixture has a short section name and a five-byte payload,
            # so both the Wasm name length and the section length fit one byte.
            desc = _read(destination / "model.json")
            payload = b"\x01" + desc["n_algebraic"].to_bytes(4, "little")
            certificate = (
                bytes((0, len(section_name) + 1 + len(payload), len(section_name)))
                + section_name
                + payload
            )
            baseline_module = (destination / "model.wasm").read_bytes()
            expected = (
                baseline_module + certificate
                if name == "independent_root"
                else baseline_module
            )
            if (generated / "model.wasm").read_bytes() != expected:
                raise ValueError(
                    f"{name} changed outside the expected module certificate"
                )
            if _read(generated / "model.json") != _read(destination / "model.json"):
                raise ValueError(f"{name} changed its model/2 description")
            feature_directory = generated.name
        for native, host in [(True, "native"), (False, "wasm")]:
            fixture_jobs.append(_job(f"{name}-{host}", name, request, native))
            certified_jobs.append(
                _job(f"{name}-{host}", feature_directory, request, native)
            )

    sweep = []
    compiled = set()
    for name, case in spec["sweep"].items():
        model = case["model"]
        directory = args.out / model
        if model not in compiled:
            _compile_model(args.baseline_cli, args.models / f"{model}.xml", directory)
            compiled.add(model)
        description = _read(directory / "model.json")
        request = copy.deepcopy(spec["request"])
        request.update(
            end=case["end"],
            output={"uniform": {"steps": 100}},
            preinit=case["preinit"],
            selections=["time", *(state["id"] for state in description["states"])],
        )
        request["settings"].update(case["settings"])
        sweep.append(_job(name, model, request, True))
    _write(args.out / "jobs.json", fixture_jobs)
    _write(args.out / "jobs-candidate.json", certified_jobs)
    _write(args.out / "sweep.json", sweep)
    _write(
        args.out / "gmres.json", [j for j in sweep if j["name"] == "perfusion-gmres"]
    )
    files = sorted(path for path in args.out.glob("*/model.*") if path.is_file())
    _write(
        args.out / "model-sha256.json",
        {
            str(p.relative_to(args.out)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in files
        },
    )


if __name__ == "__main__":
    main()
