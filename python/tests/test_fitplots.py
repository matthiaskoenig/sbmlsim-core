"""The figures of a fit in python: the golden specs of `sbmlsim-fitplots`, which render."""

import json
import math
from pathlib import Path

import numpy as np
import pytest
from sbmlsim_core import fitplots
from sbmlsim_core.chart import Chart

ROOT = Path(__file__).resolve().parents[2]
FITPLOTS = ROOT / "crates" / "fitplots" / "tests"
CASES = sorted((FITPLOTS / "inputs").glob("*.json"))


def golden(stem: str) -> dict:
    return json.loads(
        (FITPLOTS / "golden" / f"{stem}.json").read_text(encoding="utf-8")
    )


def test_every_plot_has_a_function_and_cases() -> None:
    plots = {path.stem.split("__")[0] for path in CASES}
    assert set(fitplots.PLOTS) == plots
    for plot in fitplots.PLOTS:
        assert callable(getattr(fitplots, plot)), plot


@pytest.mark.parametrize("path", CASES, ids=[p.stem for p in CASES])
def test_every_input_gives_the_golden_spec_which_renders(path: Path) -> None:
    plot = path.stem.split("__")[0]
    data = json.loads(path.read_text(encoding="utf-8"))
    expected = golden(path.stem)
    assert fitplots.spec(plot, data) == expected
    chart = getattr(fitplots, plot)(data)
    assert isinstance(chart, Chart)
    assert chart.spec() == expected
    assert json.loads(chart.to_json()) == expected
    assert chart.svg().startswith("<svg")


def test_numpy_arrays_and_values_which_are_not_finite() -> None:
    runs = [
        {"objective": np.float64(3.5), "status": "SolverConverged"},
        {"objective": math.inf, "status": "Failed"},
        {"objective": math.nan},
        {"objective": 4, "status": "MaxIterations"},
    ]
    plain = [
        {"objective": 3.5, "status": "SolverConverged"},
        {"objective": "Infinity", "status": "Failed"},
        {"objective": None},
        {"objective": 4, "status": "MaxIterations"},
    ]
    assert fitplots.spec("waterfall", {"runs": runs}) == fitplots.spec(
        "waterfall", {"runs": plain}
    )
    measurements = [
        {"observableId": "a", "time": 0.0, "measurement": 1.0},
        {"observableId": "a", "time": 1.0, "measurement": 2.0},
        {"observableId": "a", "time": 2.0, "measurement": 4.0},
    ]
    assert fitplots.spec(
        "goodness_of_fit",
        {"measurements": measurements, "simulated": np.array([1.1, np.nan, 3.9])},
    ) == fitplots.spec(
        "goodness_of_fit", {"measurements": measurements, "simulated": [1.1, None, 3.9]}
    )


def test_a_table_of_measurements_is_its_rows() -> None:
    pd = pytest.importorskip("pandas")
    rows = [
        {"observableId": "a", "experimentId": "e", "time": 0.0, "measurement": 1.0},
        {"observableId": "a", "experimentId": "e", "time": 1.0, "measurement": 2.0},
    ]
    table = pd.DataFrame(rows)
    simulated = [1.1, 1.9]
    assert fitplots.spec(
        "observables", {"measurements": table, "simulated": simulated}
    ) == fitplots.spec("observables", {"measurements": rows, "simulated": simulated})


def test_a_request_which_is_wrong_is_refused_with_what_is_wrong() -> None:
    with pytest.raises(ValueError, match="pie"):
        fitplots.spec("pie", {})
    with pytest.raises(ValueError, match="runs"):
        fitplots.waterfall({"runs": 3})
    with pytest.raises(ValueError, match="1 measurements and 0 simulated values"):
        fitplots.goodness_of_fit(
            {"measurements": [{"observableId": "a", "measurement": 1}], "simulated": []}
        )


def test_a_chart_of_a_spec_is_saved_and_takes_no_plots(tmp_path: Path) -> None:
    chart = fitplots.waterfall({"runs": [{"objective": 1.0}, {"objective": 2.0}]})
    for suffix in (".svg", ".png", ".json"):
        assert chart.save(tmp_path / f"waterfall{suffix}").stat().st_size > 0
    assert chart.png().startswith(b"\x89PNG")
    with pytest.raises(ValueError, match="spec"):
        chart.plot()
    # the spec of the chart is a copy
    chart.spec()["title"] = "changed"
    assert chart.spec()["title"] == "Waterfall"
    with pytest.raises(ValueError, match="figure/1"):
        Chart.from_spec({"contract": "figure/0"})
