"""Measure four paired fixture rounds and three interleaved solver-setting rounds on one CPU."""

import argparse
import hashlib
import json
import os
import random
import subprocess
from pathlib import Path


def main():
    """Run each configuration and retain every sample from the measurement driver."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path)
    parser.add_argument("--feature", required=True, type=Path)
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--jobs", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--cpu", default="6")
    parser.add_argument(
        "--fixtures-only",
        action="store_true",
        help="Repeat the production-engine comparisons only.",
    )
    args = parser.parse_args()
    args.out.mkdir(exist_ok=True, parents=True)
    env = os.environ.copy()
    for key in list(env):
        if key.startswith("SBMLSIM_BENCH_"):
            del env[key]
    env["SBMLSIM_ODE_BENCH_CACHE"] = str(args.out / "wasmtime-cache")

    def run(label, binary, jobs, settings=None):
        config = {f"SBMLSIM_BENCH_{k}": str(v) for k, v in (settings or {}).items()}
        command = ["taskset", "-c", args.cpu, binary, args.jobs / jobs]
        data = subprocess.check_output(command, env=env | config)
        json.loads(data)
        (args.out / f"{label}.json").write_bytes(data)

    for i in range(4):
        order = ["baseline", "candidate"] if i % 2 == 0 else ["candidate", "baseline"]
        for label in order:
            binary, jobs = (
                (args.baseline, "jobs.json")
                if label == "baseline"
                else (args.feature, "jobs-candidate.json")
            )
            run(f"fixture-{i}-{label}", binary, jobs)

    settings = {
        "control": {},
        "fused": {"FUSED": 1},
        "setup40": {"SETUP_INTERVAL": 40},
        "jac102": {"JAC_INTERVAL": 102},
        "analytic-jv": {"ANALYTIC_JV": 1},
    }
    for i in range(0 if args.fixtures_only else 3):
        order = list(settings)
        random.Random(480 + i).shuffle(order)
        for label in order:
            jobs = "gmres.json" if label == "analytic-jv" else "sweep.json"
            run(f"sweep-{i}-{label}", args.probe, jobs, settings[label])

    hashes = {
        k: hashlib.sha256(path.read_bytes()).hexdigest()
        for k, path in [
            ("baseline", args.baseline),
            ("candidate", args.feature),
            ("probe", args.probe),
        ]
    }
    (args.out / "driver-sha256.json").write_text(json.dumps(hashes, indent=2) + "\n")


if __name__ == "__main__":
    main()
