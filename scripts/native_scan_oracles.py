"""Generate native scan oracles using an sbmlsim checkout's official fixture generator.

Run in an environment containing the matching sbmlsim and sbmlsim-core releases:
python scripts/native_scan_oracles.py /path/to/sbmlsim
"""

import argparse
import hashlib
import json
import platform
import sys
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

CASES = {
    "multiple_dosing",
    "pk_oral",
    "tutorial_scan",
    "failing_point",
    "failing_point_raise",
    # hctz takes the sparse solver: the record of `testdata/scan` was written with KLU
    "time_unit_hr_quantities",
}
ADAPTIVE = {"multiple_dosing", "pk_oral", "tutorial_scan"}


def _fixed_case(case):
    def build():
        scan, observables = case.build()
        getattr(scan, "simulation", scan).steps = 288
        return scan, observables

    return replace(case, name=f"{case.name}_fixed", build=build)


OUT = Path(__file__).resolve().parents[1] / "testdata" / "scan" / "native"


def _run(run, load, simulator_type, case):
    artifacts = []

    def capture(simulator, *args, **kwargs):
        model = load(simulator, *args, **kwargs)
        loaded = model.loaded
        if loaded.backend != "native-c":
            raise ValueError(f"{case.name} used backend {loaded.backend}")
        provenance = dict(loaded.native_c_provenance)
        library = Path(provenance.pop("library_path"))
        if (
            hashlib.sha256(library.read_bytes()).hexdigest()
            != provenance["library_sha256"]
        ):
            raise ValueError(f"{case.name} native library digest mismatch")
        artifacts.append({"backend": loaded.backend, **provenance})
        return model

    with patch.object(simulator_type, "load", capture):
        fixture, sbml = run(case)
    return fixture, sbml, artifacts


def main() -> None:
    """Write native reference data and the provenance of each loaded library."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sbmlsim", type=Path)
    parser.add_argument("--out", type=Path, default=OUT)
    options = parser.parse_args()
    sys.path.insert(0, str(options.sbmlsim.resolve() / "scripts"))
    import sbmlsim
    import sbmlsim_core
    import scan_fixtures
    from sbmlsim.simulator import Simulator

    options.out.mkdir(parents=True, exist_ok=True)
    records = {}
    load = Simulator.load
    cases = [case for case in scan_fixtures.cases() if case.name in CASES]
    cases += [_fixed_case(case) for case in cases if case.name in ADAPTIVE]
    for case in cases:
        fixture, sbml, artifacts = _run(scan_fixtures.run_case, load, Simulator, case)
        if not artifacts:
            raise ValueError(f"{case.name} did not load a model")
        content = scan_fixtures.dumps(fixture).encode()
        (options.out / f"{case.name}.json").write_bytes(content)
        records[case.name] = {
            "fixture_sha256": hashlib.sha256(content).hexdigest(),
            "sbml_sha256": hashlib.sha256(sbml.read_bytes()).hexdigest(),
            "models": artifacts,
        }
    if set(records) != CASES | {f"{name}_fixed" for name in ADAPTIVE}:
        raise ValueError("The sbmlsim checkout is missing native scan oracle cases")
    provenance = {
        "sbmlsim": sbmlsim.__version__,
        "sbmlsim_core": sbmlsim_core.__version__,
        "system": platform.system(),
        "machine": platform.machine(),
        "libc": list(platform.libc_ver()),
        "cases": records,
    }
    (options.out / "provenance.json").write_text(
        json.dumps(provenance, indent=2) + "\n"
    )


if __name__ == "__main__":
    main()
