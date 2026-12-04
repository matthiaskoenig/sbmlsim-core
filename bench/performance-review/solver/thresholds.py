"""Measure the CVODE gamma and IDA cj linear setup thresholds on one native CPU."""

import argparse
import copy
import gzip
import hashlib
import json
import os
import subprocess
from pathlib import Path
from statistics import median

import numpy as np


def analytic_dae(job, outputs):
    """Evaluate the closed-form fixture solution at the requested sample times."""
    t = outputs.reshape(-1, len(job["request"]["selections"]))[:, 0]
    name = job["directory"].name
    if name == "delay_algebraic":
        x = 1 + t + np.maximum(t - 1, 0) ** 2 / 2 + np.maximum(t - 2, 0) ** 3 / 6
        columns = [t, x, x**2]
    elif name == "ida_difference":
        columns = [t, 1 + t**2]
    else:
        z = np.where(t < 1, 1, 2)
        triggered = t > 1.5 if name == "independent_root" else z > 1.5
        columns = [t, t + np.maximum(t - 1, 0), z, 2 * triggered]
    return np.column_stack(columns).ravel()


def main():
    """Run three order-balanced blocks per solver and save the complete measurements."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--jobs", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--cpu", default="6")
    args = parser.parse_args()
    args.out.mkdir(exist_ok=True, parents=True)
    env = {k: v for k, v in os.environ.items() if not k.startswith("SBMLSIM_BENCH_")}
    env["SBMLSIM_ODE_BENCH_CACHE"] = str(args.out / "wasmtime-cache")

    def read_jobs(filename):
        jobs = json.loads((args.jobs / filename).read_text())
        for job in jobs:
            job["directory"] = (args.jobs / job["directory"]).resolve()
        return jobs

    ode = read_jobs("sweep.json")
    dae = [
        j
        for j in read_jobs("jobs.json")
        if j["native"]
        and j["directory"].name
        in {"delay_algebraic", "ida_difference", "independent_root", "dependent_root"}
    ]
    reference = copy.deepcopy(ode)
    for job in reference:
        job["request"]["settings"].update(
            linear_solver="klu",
            jacobian="analytic",
            relative_tolerance=1e-10,
            absolute_tolerance={"scalar": 1e-14},
        )

    def run(jobs, options, dump=None):
        config = {f"SBMLSIM_BENCH_{k}": str(v) for k, v in options.items()}
        if dump is not None:
            dump.mkdir(exist_ok=True)
            config["SBMLSIM_BENCH_DUMP"] = str(dump)
        path = args.out / "current-jobs.json"
        path.write_text(json.dumps(jobs, default=str))
        command = ["taskset", "-c", args.cpu, args.probe, path]
        return json.loads(subprocess.check_output(command, env=env | config))

    raw = {}
    summary = {}
    run(reference, {}, args.out / "reference")
    for group, jobs, knob, values in [
        ("cvode", ode, "DELTA_GAMMA", [0.30, 0.15, 0.60]),
        ("ida", dae, "DELTA_CJ", [0.25, 0.10, 0.50]),
    ]:
        rounds = []
        for i in range(3):
            block = {}
            for value in values[i:] + values[:i]:
                rows = run(jobs, {knob: value})
                (args.out / f"{group}-{i}-{value}.json").write_text(json.dumps(rows))
                block[value] = {r["name"]: r for r in rows}
            rounds.append(block)
        raw[group] = rounds
        base = values[0]
        for value in values:
            run(jobs, {knob: value}, args.out / f"{group}-{value}")
        for job in jobs:
            name = job["name"]
            stats = job["request"]["settings"]
            atol, rtol = (
                stats["absolute_tolerance"]["scalar"],
                stats["relative_tolerance"],
            )
            filename = f"{name}.bin"
            baseline = np.fromfile(args.out / f"{group}-{base}" / filename, dtype="<f8")
            ref = (
                np.fromfile(args.out / "reference" / filename, dtype="<f8")
                if group == "cvode"
                else analytic_dae(job, baseline)
            )
            summary[name] = {}
            for value in values:
                rows = [block[value][name] for block in rounds]
                assert all(row["stats"] == rows[0]["stats"] for row in rows)
                assert all(row["result_hash"] == rows[0]["result_hash"] for row in rows)
                samples = [median(row["samples_s"]) for row in rows]
                ratios = [
                    s / median(block[base][name]["samples_s"])
                    for s, block in zip(samples, rounds, strict=True)
                ]
                output = np.fromfile(
                    args.out / f"{group}-{value}" / filename, dtype="<f8"
                )
                assert output.shape == baseline.shape == ref.shape
                assert np.isfinite(output).all() and np.isfinite(ref).all()
                error = np.abs(output - ref)
                summary[name][value] = {
                    "median_us": 1e6 * median(samples),
                    "median_paired_ratio": median(ratios),
                    "paired_ratios": ratios,
                    "changed_output_bits": int(
                        np.count_nonzero(output.view("<u8") != baseline.view("<u8"))
                    ),
                    "max_abs_change": float(np.max(np.abs(output - baseline))),
                    "max_abs_reference_error": float(np.max(error)),
                    "max_weighted_reference_error": float(
                        np.max(error / (atol + rtol * np.abs(ref)))
                    ),
                    "linear_setups": rows[0]["stats"][5],
                }
    result = {
        "probe_sha256": hashlib.sha256(args.probe.read_bytes()).hexdigest(),
        "cpu": args.cpu,
        "summary": summary,
        "raw": raw,
    }
    packed = json.dumps(result, separators=(",", ":"), allow_nan=False).encode()
    (args.out / "thresholds.json.gz").write_bytes(gzip.compress(packed, mtime=0))


if __name__ == "__main__":
    main()
