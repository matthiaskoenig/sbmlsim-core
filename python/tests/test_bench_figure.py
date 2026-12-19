"""The page of the benchmark of the hosts: its record, its spreads and its relative times.

`scripts/bench_figure.py` draws the figure of `docs/benchmarks.md` with matplotlib, which the
tests do not need: the module imports it only to draw, so the generated parts of the page, the
record of the run, the spreads of the cells, the relative times and the geometric means are
tested on the committed data in `bench/hosts.json` and `bench/hosts-models.json`.
"""

from __future__ import annotations

import copy
import importlib.util
import json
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


DATA = ROOT / "bench" / "hosts.json"


def _cells() -> tuple[list, list[str]]:
    cells, models, _data = bench.read_data(DATA)
    return cells, models


def test_the_page_starts_with_the_build_the_data_records() -> None:
    *_, data = bench.read_data(DATA)
    measured = data["measured"]
    lines = (ROOT / "docs" / "benchmarks.md").read_text(encoding="utf-8").splitlines()
    assert lines[0] == "# Benchmarks"
    assert lines[2] == bench.MARKER.format(DATA.name, "version")
    version = measured["sbmlsim_core_version"]
    assert lines[3].startswith(f"**sbmlsim-core [{version}](")
    assert f"commit [{measured['commit'][:7]}](" in lines[3]
    header = "\n".join(lines[3 : lines.index(bench.END)])
    assert measured["date"][:10] in header
    assert measured["native_backend"].upper() in header
    for tool in ("libroadrunner", "python", "numpy", "node", "chrome"):
        assert measured["tools"][tool] in header
    # the measured binary and the checkout it was built from agree, without local changes
    assert re.fullmatch(r"\d+\.\d+\.\d+", version)
    assert re.fullmatch(r"[0-9a-f]{40}", measured["commit"])
    assert measured["dirty"] is False


def test_the_generated_parts_of_the_page_are_the_ones_of_the_committed_data() -> None:
    cells, models, data = bench.read_data(DATA)
    page = (ROOT / "docs" / "benchmarks.md").read_text(encoding="utf-8")
    assert bench.render_page(page, bench.parts(cells, models, data)) == page
    caption = bench.caption_part(data)
    assert f"median of {data['measured']['rounds']} rounds" in caption
    assert "interquartile range" in caption


@pytest.mark.parametrize("missing", [None, *bench.provenance.REQUIRED])
def test_data_without_the_record_of_its_run_is_refused(
    missing: str | None, tmp_path: Path
) -> None:
    data = json.loads(DATA.read_text(encoding="utf-8"))
    broken = copy.deepcopy(data)
    if missing is None:
        del broken["measured"]
    else:
        del broken["measured"][missing]
    path = tmp_path / "hosts.json"
    path.write_text(json.dumps(broken), encoding="utf-8")
    with pytest.raises(ValueError, match="measured"):
        bench.read_data(path)


@pytest.mark.parametrize(
    "path", [DATA, bench.LOCAL_DATA, DATA.with_name("hosts-c-dev.json")]
)
def test_every_cell_has_the_rounds_of_its_spread(path: Path) -> None:
    cells, _models, data = bench.read_data(path)
    for cell in cells:
        assert len(cell.rounds) == data["measured"]["rounds"]
        assert cell.q1 <= cell.ms <= cell.q3
        assert min(cell.rounds) <= cell.q1 and cell.q3 <= max(cell.rounds)
    with pytest.raises(ValueError, match="two rounds"):
        bench._cell("m", "native", "dense", 6, [1.0])


def test_the_spread_is_the_interquartile_range_of_the_rounds() -> None:
    # linear interpolation between the sorted values, numpy's default
    assert bench.quartiles([1.0, 2.0, 3.0, 4.0, 5.0]) == (2.0, 4.0)
    assert bench.quartiles([4.0, 1.0, 3.0, 2.0]) == (1.75, 3.25)
    # half the interquartile range to one digit, the median to the same decimal
    cell = bench._cell("m", "native", "dense", 6, [0.130, 0.135, 0.139, 0.143, 0.148])
    assert bench.with_spread(cell) == "0.139&nbsp;±&nbsp;0.004"
    cell = bench._cell("m", "native", "dense", 6, [37.0, 37.1, 37.3, 37.2, 36.9])
    assert bench.with_spread(cell) == "37.1&nbsp;±&nbsp;0.1"
    # a spread which rounds up to the next decade keeps one digit
    cell = bench._cell("m", "native", "dense", 6, [1.0, 1.0, 1.0198, 1.0198])
    assert bench.with_spread(cell) == "1.01&nbsp;±&nbsp;0.01"
    flat = bench._cell("m", "chrome", "dense", 6, [0.025, 0.025, 0.025])
    assert bench.with_spread(flat) == "0.025&nbsp;±&nbsp;0"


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
    cell = bench._cell("m", "roadrunner", "sparse", 6, [2.0, 2.0])
    assert bench.relative(cell, None) is None
    zero = bench._cell("m", "native", "sparse", 6, [0.0, 0.0])
    assert bench.relative(cell, zero) is None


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
    # the large model is measured with the sparse solver alone
    assert means["dense"]["native"] == (1.0, 4)
    assert means["sparse"]["native"] == (1.0, 5)
    # a model without the time of the reference is left out of every mean
    kept = [c for c in cells if not (c.model == "demo" and c.engine == "native")]
    without = bench.relative_means(kept, models)
    assert without["dense"]["native"] == (1.0, 3)
    assert without["sparse"]["roadrunner"][1] == 4
    by = {(c.model, c.engine, c.solver): c for c in cells}
    ratios = [
        by[(m, "roadrunner", "sparse")].ms / by[(m, "native", "sparse")].ms
        for m in models
        if m != "demo"
    ]
    assert without["sparse"]["roadrunner"][0] == pytest.approx(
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
    assert all(r.split(" | ")[2] == "**1.00**" for r in rows)
    assert "| roadrunner |" in relative.splitlines()[2]
    assert re.search(r"\| geometric mean of 4 \| dense \| \*\*1\.00\*\* \|", relative)
    assert re.search(r"\| geometric mean of 5 \| sparse \| \*\*1\.00\*\* \|", relative)
    # every time of the table of times carries its spread
    times = tables[: tables.index("### Relative to sbmlsim-core native")]
    for row in (r for r in times.splitlines() if "&nbsp;(" in r):
        assert row.count("&nbsp;±&nbsp;") == len(bench.ENGINES)


def test_the_hosts_take_the_engine_colours_of_sbmlsim_compare() -> None:
    """The three hosts are sbmlsim-core and roadrunner is roadrunner, in both modes."""
    for mode in ("light", "dark"):
        for host in bench.CORE_HOSTS:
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
