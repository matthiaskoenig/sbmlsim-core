"""Concurrent clients of one native model cache, including live mapped Windows DLLs."""

import multiprocessing
import os
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
from test_batch import ROOT, request

SBML = (ROOT / "crates/host/tests/decay.xml").read_text()


_barrier = None


def initialize(barrier):
    global _barrier
    _barrier = barrier


def load_and_hold(directory):
    import sbmlsim_core

    runtime = sbmlsim_core.Runtime(backend="native-c", cache_dir=directory)
    if _barrier is not None:
        _barrier.wait(timeout=60)
    model = runtime.load_sbml(SBML)
    if _barrier is not None:
        # Keep the mapping alive until every other process has finished publication.
        _barrier.wait(timeout=60)
    result = model.instance().simulate(request(end=2.0, steps=4))
    provenance = model.native_c_provenance
    assert provenance is not None
    return provenance["library_sha256"], result.values.tolist()


def test_processes_build_one_immutable_native_library(tmp_path, monkeypatch):
    # Count actual compilations, forwarding the compiler identity probes unchanged.
    monkeypatch.chdir(tmp_path)
    monkeypatch.setenv("MODEL_REAL_CC", os.environ.get("CC", "cc"))
    monkeypatch.setenv(
        "PATH", str(Path(sys.executable).parent) + os.pathsep + os.environ["PATH"]
    )
    monkeypatch.setenv("CC", "python compiler.py")
    (tmp_path / "compiler.py").write_text(
        "import os, subprocess, sys\n"
        "from pathlib import Path\n"
        "if '-o' in sys.argv:\n"
        "    Path(f'{os.getpid()}.build').touch()\n"
        "sys.exit(subprocess.call([*os.environ['MODEL_REAL_CC'].split(), *sys.argv[1:]]))\n"
    )
    context = multiprocessing.get_context("spawn")
    cache = tmp_path / "models"
    with ProcessPoolExecutor(
        4, mp_context=context, initializer=initialize, initargs=(context.Barrier(4),)
    ) as pool:
        futures = [pool.submit(load_and_hold, cache) for _ in range(4)]
        answers = [future.result(timeout=90) for future in futures]
    # An independent process with no live in-process handle uses the published model too.
    with ProcessPoolExecutor(1, mp_context=context) as pool:
        answers.append(pool.submit(load_and_hold, cache).result(timeout=90))
    for digest, values in answers:
        assert digest == answers[0][0]
        np.testing.assert_array_equal(values, answers[0][1])
    assert len(list(tmp_path.glob("*.build"))) == 1
