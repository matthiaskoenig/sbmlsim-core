#!/bin/bash
#SBATCH --job-name=sbmlsim-core-dsmts
#SBATCH --partition=standard
#SBATCH --nodes=1
#SBATCH --ntasks=1
#SBATCH --cpus-per-task=32
#SBATCH --mem=16G
#SBATCH --time=01:00:00
#SBATCH --output=dsmts-%j.log
#
# The stochastic cases of the SBML Test Suite (DSMTS) and the benchmark of the replicates of
# a stochastic simulation, as one Slurm job on one node:
#
#     sbatch --chdir <work directory> --export=ALL,SBMLSIM_CORE=<binary>,DSMTS_CASES=<cases> \
#         scripts/dsmts.sbatch
#
# SBMLSIM_CORE           the command line `sbmlsim-core`, built for the glibc of the node with
#                        the feature `browser` (docs/stochastic.md says how)
# DSMTS_CASES            the directory of the cases (`python3 scripts/dsmts.py download`)
# SBMLSIM_CORE_MODELS    `testdata/models` of the repository, for the benchmark
# SBMLSIM_CORE_BASELINE  optional, another build of the command line which the benchmark
#                        measures as well, for a comparison of two versions
# DSMTS_OUT              where the results are written (`results` in the work directory)
#
# The results: `dsmts.json` and `dsmts.md` of 10000 replicates per case, `dsmts-1e6.json` and
# `dsmts-1e6.md` of 1000000 replicates of the 39 cases of the DSMTS, and `replicates.json`,
# the measurements of the benchmark.
set -uo pipefail

BIN=${SBMLSIM_CORE:?the path of sbmlsim-core}
CASES=${DSMTS_CASES:?the directory of the cases}
MODELS=${SBMLSIM_CORE_MODELS:?testdata/models of the repository}
OUT=${DSMTS_OUT:-$PWD/results}
THREADS=${SLURM_CPUS_PER_TASK:-$(nproc)}
# the compiled models of the JIT and the C target stay in the work directory
export XDG_CACHE_HOME=${XDG_CACHE_HOME:-$PWD/cache}
mkdir -p "$OUT/replicates" "$XDG_CACHE_HOME"

echo "job ${SLURM_JOB_ID:-none} on $(hostname), $THREADS threads"
grep -m1 "model name" /proc/cpuinfo
"$BIN" --version
status=0

"$BIN" dsmts "$CASES" -n 10000 --threads "$THREADS" \
    --json "$OUT/dsmts.json" --markdown "$OUT/dsmts.md" || status=1
"$BIN" dsmts "$CASES" --only 1-39 -n 1000000 --threads "$THREADS" \
    --json "$OUT/dsmts-1e6.json" --markdown "$OUT/dsmts-1e6.md" || status=1

# the benchmark: a model of two reactions and rings of 10, 100 and 1000 reactions, on one
# thread of the native engine with the model code of the JIT, on one thread of engine.wasm in
# wasmtime, and on every thread of the job
measure() {
    local name=$1 binary=$2
    shift 2
    "$binary" replicates "$@" --rounds 5 --json "$OUT/replicates/$name.json" >/dev/null ||
        echo "the measurement $name failed"
}
for build in current baseline; do
    binary=$BIN
    if [ "$build" = baseline ]; then
        binary=${SBMLSIM_CORE_BASELINE:-}
        [ -n "$binary" ] || continue
    fi
    for model in "immigration_death $MODELS/immigration_death.xml --end 100 -n 20000" \
        "ring10 --ring 10 --end 20 -n 5000" \
        "ring100 --ring 100 --end 5 -n 1000" \
        "ring1000 --ring 1000 --end 1 -n 100"; do
        read -r name arguments <<<"$model"
        # shellcheck disable=SC2086
        measure "$build-$name-native-1" "$binary" $arguments --threads 1
        # shellcheck disable=SC2086
        measure "$build-$name-wasm-1" "$binary" $arguments --engine wasm
        # shellcheck disable=SC2086
        measure "$build-$name-native-$THREADS" "$binary" $arguments --threads "$THREADS"
    done
done
# one JSON array of the measurements, each with the name of its file
{
    echo "["
    first=1
    for file in "$OUT"/replicates/*.json; do
        [ -e "$file" ] || continue
        [ $first = 1 ] || echo ","
        first=0
        printf '{"name": "%s", "measurement": ' "$(basename "$file" .json)"
        cat "$file"
        echo "}"
    done
    echo "]"
} >"$OUT/replicates.json"
exit $status
