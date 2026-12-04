"""Compare two frozen simulation drivers in alternating, CPU-pinned processes.

Build the same ``ode_performance`` example before and after a change, save both
executables, and pass a frozen job file containing absolute model directories.
Run without concurrent builds or other benchmarks. Timings exclude compilation
and loading. Each driver also records output hashes and solver counters.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import statistics
import subprocess
import tempfile
from pathlib import Path


def digest(path: Path) -> str:
    """Return the hash of a frozen input."""
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> None:
    """Measure alternating processes and retain all samples and diagnostics."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--jobs", type=Path, required=True)
    parser.add_argument("--models", type=Path, help="override the model directory root")
    parser.add_argument(
        "--cache-dir", type=Path, help="reuse a machine-code cache directory"
    )
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--cpu", type=int, default=2)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    if args.cpu not in os.sched_getaffinity(0):
        parser.error("--cpu is outside the process affinity")
    jobs = json.loads(args.jobs.read_text())
    inputs = {str(args.jobs.resolve()): digest(args.jobs)}
    for job in jobs:
        directory = Path(job["directory"])
        if args.models is not None:
            directory = args.models.resolve() / directory.name
        elif not directory.is_absolute():
            directory = args.jobs.resolve().parent / directory
        job["directory"] = str(directory)
        for name in ("model.wasm", "model.json"):
            path = Path(job["directory"]) / name
            inputs[str(path.resolve())] = digest(path)
    data = {
        "cpu": args.cpu,
        "rounds": args.rounds,
        "inputs": inputs,
        "drivers": {
            name: {"path": str(path.resolve()), "sha256": digest(path)}
            for name, path in [
                ("baseline", args.baseline),
                ("candidate", args.candidate),
            ]
        },
        "processes": [],
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    environment = os.environ.copy()
    names = {"baseline": args.baseline, "candidate": args.candidate}
    with tempfile.TemporaryDirectory() as temporary:
        environment["SBMLSIM_ODE_BENCH_CACHE"] = str(
            args.cache_dir.resolve() if args.cache_dir else Path(temporary) / "cache"
        )
        resolved_jobs = Path(temporary) / "jobs.json"
        resolved_jobs.write_text(json.dumps(jobs))
        for round_index in range(args.rounds):
            order = (
                ["baseline", "candidate", "candidate", "baseline"]
                if round_index % 2 == 0
                else ["candidate", "baseline", "baseline", "candidate"]
            )
            for name in order:
                result = subprocess.run(
                    [
                        "taskset",
                        "-c",
                        str(args.cpu),
                        str(names[name].resolve()),
                        str(resolved_jobs),
                    ],
                    env=environment,
                    text=True,
                    capture_output=True,
                    check=True,
                )
                measurements = json.loads(result.stdout)
                data["processes"].append(
                    {"round": round_index, "driver": name, "measurements": measurements}
                )
                args.out.write_text(json.dumps(data, indent=2) + "\n")
                print(f"round {round_index + 1}: {name} complete", flush=True)
    summary = []
    for job in jobs:
        measured = {
            name: [
                next(
                    item
                    for item in process["measurements"]
                    if item["name"] == job["name"]
                )
                for process in data["processes"]
                if process["driver"] == name
            ]
            for name in names
        }
        times = {
            name: [statistics.median(item["samples_s"]) for item in items]
            for name, items in measured.items()
        }
        baseline = statistics.median(times["baseline"])
        candidate = statistics.median(times["candidate"])
        paired_ratios = [
            feature / reference
            for reference, feature in zip(
                times["baseline"], times["candidate"], strict=True
            )
        ]
        hashes = {item["result_hash"] for items in measured.values() for item in items}
        counters = {
            tuple(item["stats"]) for items in measured.values() for item in items
        }
        summary.append(
            {
                "name": job["name"],
                "baseline_s": baseline,
                "candidate_s": candidate,
                "ratio": statistics.median(paired_ratios),
                "ratio_of_medians": candidate / baseline,
                "paired_ratios": paired_ratios,
                "process_medians_s": times,
                "output_bits_equal": len(hashes) == 1,
                "counters_equal": len(counters) == 1,
            }
        )
    data["summary"] = summary
    args.out.write_text(json.dumps(data, indent=2) + "\n")
    for item in summary:
        print(
            f"{item['name']}: {item['ratio']:.4f}x; "
            f"bits={item['output_bits_equal']} counters={item['counters_equal']}"
        )


if __name__ == "__main__":
    main()
