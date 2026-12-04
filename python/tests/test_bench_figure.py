"""The tables of the benchmark of the hosts: the times relative to sbmlsim-core native.

`scripts/bench_figure.py` draws the figure of `docs/benchmarks.md` with matplotlib, which the
tests do not need: the module imports it only to draw, so its tables, its relative times and
its geometric means are tested on the committed data `bench/hosts.json` alone.
"""

from __future__ import annotations

import importlib.util
import math
import re
import sys
from pathlib import Path
from types import ModuleType

import pytest

ROOT = Path(__file__).resolve().parents[2]


def _load() -> ModuleType:
    spec = importlib.util.spec_from_file_location(
        "bench_figure", ROOT / "scripts" / "bench_figure.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


bench = _load()


def _cells() -> tuple[list, list[str]]:
    return bench.read_data(ROOT / "bench" / "hosts.json")


def test_the_reference_is_exactly_one() -> None:
    cells, _models = _cells()
    by = {(c.model, c.engine, c.solver): c for c in cells}
    for cell in cells:
        reference = by[(cell.model, bench.REFERENCE, cell.solver)]
        ratio = bench.relative(cell, reference)
        assert ratio == cell.ms / reference.ms
        if cell.engine == bench.REFERENCE:
            assert ratio == 1.0


def test_a_missing_time_of_the_reference_has_no_relative_time() -> None:
    cell = bench._cell("m", "roadrunner", "klu", 2.0, 6, [])
    assert bench.relative(cell, None) is None
    assert bench.relative(cell, bench._cell("m", "native", "klu", 0.0, 6, [])) is None


def test_the_geometric_mean_is_the_mean_of_ratios() -> None:
    assert bench.geometric_mean([2.0, 0.5]) == 1.0
    assert bench.geometric_mean([1.0, 1.0, 1.0]) == 1.0
    assert bench.geometric_mean([2.0, 8.0]) == pytest.approx(4.0, rel=1e-15)
    with pytest.raises(ValueError, match="at least one"):
        bench.geometric_mean([])
    for bad in ([1.0, 0.0], [1.0, -1.0], [math.inf], [math.nan]):
        with pytest.raises(ValueError, match="positive"):
            bench.geometric_mean(bad)


def test_the_means_leave_out_a_model_without_the_reference() -> None:
    cells, models = _cells()
    means = bench.relative_means(cells, models)
    # the large model is measured with KLU alone
    assert means["dense"]["native"] == (1.0, 4)
    assert means["klu"]["native"] == (1.0, 5)
    # a model without the time of the reference is left out of every mean
    kept = [c for c in cells if not (c.model == "demo" and c.engine == "native")]
    without = bench.relative_means(kept, models)
    assert without["dense"]["native"] == (1.0, 3)
    assert without["klu"]["roadrunner"][1] == 4
    by = {(c.model, c.engine, c.solver): c for c in cells}
    ratios = [
        by[(m, "roadrunner", "klu")].ms / by[(m, "native", "klu")].ms
        for m in models
        if m != "demo"
    ]
    assert without["klu"]["roadrunner"][0] == pytest.approx(
        math.prod(ratios) ** (1 / len(ratios)), rel=1e-14
    )


def test_the_tables_of_the_page_are_the_ones_of_the_committed_data() -> None:
    cells, models = _cells()
    tables = bench.tables(cells, models)
    page = (ROOT / "docs" / "benchmarks.md").read_text(encoding="utf-8")
    assert tables in page
    relative = tables[tables.index("### Relative to sbmlsim-core native") :]
    rows = [r for r in relative.splitlines() if "&nbsp;(" in r]
    # sbmlsim-core native is 1 on every model and solver, roadrunner has a column
    assert all(r.split(" | ")[2] == "**1**" for r in rows)
    assert "| roadrunner |" in relative.splitlines()[2]
    assert re.search(r"\| geometric mean of 4 \| dense \| \*\*1\*\* \|", relative)
    assert re.search(r"\| geometric mean of 5 \| klu \| \*\*1\*\* \|", relative)


def test_the_hosts_take_the_engine_colours_of_sbmlsim_compare() -> None:
    """The four hosts are sbmlsim-core and roadrunner is roadrunner, in both modes."""
    for mode in ("light", "dark"):
        for host in ("native", "node", "chrome", "wasmtime"):
            assert bench.COLORS[mode][host] == bench.ENGINE_COLORS["core"][mode]
        assert (
            bench.COLORS[mode]["roadrunner"] == bench.ENGINE_COLORS["roadrunner"][mode]
        )
    assert set(bench.ENGINE_COLORS) == {
        "core",
        "roadrunner",
        "copasi",
        "amici",
        "opencor",
    }
