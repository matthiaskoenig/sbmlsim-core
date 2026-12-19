# /// script
# requires-python = ">=3.14,<3.15"
# dependencies = [
#     "matplotlib>=3.10",
# ]
# ///
"""The data, the generated parts and the figure of the page Benchmarks.

    uv run scripts/bench_hosts.py ... --out target/bench/sb   # a new run, see its docstring
    uv run scripts/bench_figure.py target/bench/sb             # its data, page and figures
    uv run scripts/bench_figure.py                             # the page from the data alone
    uv run scripts/bench_figure.py --check                     # the page is the data's

A run of `scripts/bench_hosts.py` writes one JSON file per engine, `<prefix>-<engine>.json`,
and the record of the run, `<prefix>-measured.json` (`scripts/provenance.py`: the version and
the commit of sbmlsim-core, the date, the machine, its load and the versions of the tools).
Given that prefix, this script writes the run into the committed data of the page (`--data`,
`bench/hosts.json`: the record and, for every model, engine and solver, the medians of its
rounds); given nothing, it reads the data. Either way it writes the generated parts of
`docs/benchmarks.md` (`--page`: the line under the title which says what was measured, the
caption of the figure with the rounds of a cell, and the tables) and the figure of the page as
two files, one for each mode of the documentation (`--out`, `benchmark-hosts-light.png` and
`-dark.png`). Nothing between the markers of the page is edited by hand, and a data file
without its record is refused (`provenance.require`).

A cell is the median of the medians of its rounds, and its spread is the interquartile range of
those round medians (`quartiles`, the 25th to the 75th percentile, linear interpolation): the
whiskers of the figure span it and the table of times gives the median ± half of it. Every time
is also reported relative to sbmlsim-core, the native engine with the same solver on the same
model (`relative`), so `native` is exactly 1 and every other engine reads as so many times its
time; the means over the models are geometric (`geometric_mean`), the mean of ratios.

The figure is a panel per model, a row per engine and a logarithmic axis, the dot of the median
of a configuration of a solver. The left column of panels is the time of one simulation and
the right one the time relative to sbmlsim-core native, with a dashed line at 1 where it is.
Every panel holds every engine in the order of the tables, so a row is one engine across the
whole figure. The colour of a dot is its engine in the palette of sbmlsim-compare
(`ENGINE_COLORS`), so the three hosts of sbmlsim-core share its blue and roadrunner has its own
colour, and identity is the label of the row and not the colour alone; the marker is the
solver.
"""

from __future__ import annotations

import argparse
import json
import math
import statistics
import sys
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import TYPE_CHECKING, Any, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import provenance

if TYPE_CHECKING:
    from matplotlib.figure import Figure

ROOT = Path(__file__).resolve().parent.parent

#: The engines of the tables and of the figure, in order, by the suffix of their file.
ENGINES: tuple[tuple[str, str], ...] = (
    ("native", "native"),
    ("node", "node"),
    ("chrome", "chrome"),
    ("roadrunner", "roadrunner"),
)

#: The hosts of sbmlsim-core, which run the same engine and must take the same steps.
CORE_HOSTS: tuple[str, ...] = ("native", "node", "chrome")

# the engine of the wheel, which the tables and the figure mark and every time is relative to
HIGHLIGHT: str = "native"

#: The engine every time is taken relative to: sbmlsim-core, natively, as the wheel runs it.
REFERENCE: str = HIGHLIGHT

#: The label of the line at 1 of the times relative to the reference.
REFERENCE_LABEL: str = "sbmlsim-core native = 1"

#: The label of the axis of a time relative to the reference.
RELATIVE_LABEL: str = "time relative to sbmlsim-core native"

#: The committed data of the page, the cells of the run it shows.
DATA: Path = ROOT / "bench" / "hosts.json"
LOCAL_DATA: Path = DATA.with_name("hosts-models.json")

#: The page.
PAGE: Path = ROOT / "docs" / "benchmarks.md"

#: The solvers of a model, in the order they are drawn and tabulated: `sparse` is the sparse
#: direct solver of the engine (`crates/sparse-lu`) and KLU of roadrunner.
SOLVERS: tuple[str, ...] = ("dense", "sparse")

#: The solver of the tables of a solver of an engine: roadrunner's sparse direct solver is KLU.
SOLVER_OF: dict[str, str] = {"klu": "sparse"}

#: The Jacobian of the configurations of sbmlsim-core which the page shows, the one sbmlsim
#: simulates with; roadrunner has its difference quotients.
JACOBIAN: str = "analytic"

#: The counters of the integrator the hosts of sbmlsim-core are compared by: Node and Chrome
#: run the same `engine.wasm` and `model.wasm` and agree to the bit. The native model code of
#: the C target calls `exp`, `log` and `pow` of `<math.h>`, which glibc dispatches to variants
#: with fused multiply-adds on a processor which has them, while mathlib is their port without
#: (`crates/mathlib`), so a model with them may take other steps natively: the perfusion does
#: on an i7-12700 in 0.86.0 and 0.87.0 alike, and takes the steps of `model.wasm` under
#: `GLIBC_TUNABLES=glibc.cpu.hwcaps=-FMA,-AVX2`.
COUNTERS: tuple[str, ...] = (
    "steps",
    "rhs_evals",
    "jacobian_evals",
    "linear_setups",
    "error_test_failures",
    "nonlinear_iterations",
    "nonlinear_convergence_failures",
)

#: The colours of the engines, light and dark. They mirror `ENGINE_COLORS` of the palette of
#: sbmlsim-compare (`docs/dashboard/data.js` and `sbmlsim_compare.palette` of
#: matthiaskoenig/sbmlsim-compare), so an engine is one colour wherever a benchmark of it is
#: shown: at least 3:1 against the surface of its mode and apart under deuteranopia,
#: protanopia and tritanopia. A change of that palette is a change here, which a test of
#: sbmlsim-compare checks against this file.
ENGINE_COLORS: dict[str, dict[str, str]] = {
    "core": {"light": "#1a71e6", "dark": "#3580de"},
    "roadrunner": {"light": "#a95117", "dark": "#cc6320"},
    "copasi": {"light": "#219d7e", "dark": "#43be9c"},
    "amici": {"light": "#be7e09", "dark": "#f3a129"},
    "opencor": {"light": "#6c2c74", "dark": "#e4acfc"},
}

#: The engine of the palette every row of the figure is, the three hosts all sbmlsim-core.
ENGINE_OF: dict[str, str] = {
    "native": "core",
    "node": "core",
    "chrome": "core",
    "roadrunner": "roadrunner",
}

#: The colour of a row of the figure in a mode, by its engine in the palette.
COLORS: dict[str, dict[str, str]] = {
    mode: {row: ENGINE_COLORS[engine][mode] for row, engine in ENGINE_OF.items()}
    for mode in ("light", "dark")
}

MARKERS: dict[str, str] = {"dense": "o", "sparse": "D"}

INK: dict[str, dict[str, str]] = {
    "light": {
        "surface": "#ffffff",
        "primary": "#0b0b0b",
        "secondary": "#52514e",
        "grid": "#dededc",
        "highlight": "#f1f4f9",
    },
    "dark": {
        # `--brand-surface` of the dark scheme of the documentation (docs/stylesheets/brand.css),
        # as the light one is white
        "surface": "#1b1e21",
        "primary": "#f0efec",
        "secondary": "#c3c2b7",
        "grid": "#3a3a38",
        "highlight": "#232529",
    },
}

#: The markers around a generated part of the page, by its name.
MARKER: str = "<!-- generated by scripts/bench_figure.py from bench/{}: {} -->"
END: str = "<!-- end of the generated part -->"


def _plain(value: float, _position: int = 0) -> str:
    """Format a tick of a logarithmic axis as a plain number.

    Args:
        value: The value of the tick.
        _position: The position matplotlib passes and the formatter ignores.

    Returns:
        The number to three significant digits and without an exponent, e.g. `0.02` or `27.5`.
    """
    if value <= 0:
        return ""
    # `g` of the value rounded to three digits, which writes 100 and not 1e+02, and 27.5 of an
    # axis of less than a decade as it is and not as 28
    return f"{float(f'{value:.3g}'):g}"


def quartiles(rounds: Sequence[float]) -> tuple[float, float]:
    """The first and the third quartile of the medians of the rounds of a cell.

    Args:
        rounds: The medians of the rounds, at least two.

    Returns:
        The 25th and the 75th percentile, linearly interpolated between the sorted values
        (`statistics.quantiles` with the method `inclusive`, numpy's default).

    Raises:
        ValueError: For fewer than two rounds.
    """
    if len(rounds) < 2:
        raise ValueError(f"a spread needs at least two rounds, not {len(rounds)}")
    q1, _median, q3 = statistics.quantiles(rounds, n=4, method="inclusive")
    return q1, q3


class Cell(NamedTuple):
    """One measured configuration of a model.

    Attributes:
        model: The model.
        engine: The engine, a host of sbmlsim-core or roadrunner.
        solver: The linear solver.
        ms: The median of the medians of the rounds, milliseconds.
        states: The states of the model.
        rounds: The medians of the rounds, milliseconds.
        q1: The first quartile of the rounds.
        q3: The third quartile of the rounds.
    """

    model: str
    engine: str
    solver: str
    ms: float
    states: int
    rounds: tuple[float, ...]
    q1: float
    q3: float


def _cell(
    model: str,
    engine: str,
    solver: str,
    states: int,
    rounds: Sequence[float],
) -> Cell:
    """Make the cell of the medians of its rounds.

    Args:
        model: The model.
        engine: The engine.
        solver: The linear solver.
        states: The states of the model.
        rounds: The medians of the rounds, milliseconds, at least two.

    Returns:
        The cell, its time the median of the rounds and its spread their quartiles.
    """
    q1, q3 = quartiles(rounds)
    return Cell(
        model=model,
        engine=engine,
        solver=solver,
        ms=statistics.median(rounds),
        states=states,
        rounds=tuple(rounds),
        q1=q1,
        q3=q3,
    )


def read_cells(prefix: Path) -> tuple[list[Cell], list[str], dict[str, Any]]:
    """Read every measured configuration of a run of the benchmark.

    Of sbmlsim-core, the configurations of the Jacobian `JACOBIAN` and the output of the
    times are read; of roadrunner every configuration of the output of the times, KLU as the
    sparse solver.

    Args:
        prefix: The path the files share, e.g. `target/bench/sb`.

    Returns:
        The cells, the models in the order of the files and the checks of the run: whether
        every timed simulation repeated the bits of the first (`repeat_bitwise`) and whether
        Node and Chrome took the same steps everywhere (`same_counters_wasm`), and the
        configurations where native took others (`native_counters_differ`, its steps and
        those of `engine.wasm`).

    Raises:
        SystemExit: A file of an engine is missing, or a configuration is there twice.
    """
    cells: list[Cell] = []
    models: list[str] = []
    counters: dict[tuple[str, str], dict[str, tuple[int, ...]]] = {}
    bitwise = True
    for engine, suffix in ENGINES:
        path = prefix.with_name(f"{prefix.name}-{suffix}.json")
        if not path.exists():
            raise SystemExit(
                f"{path} is missing, see scripts/bench_hosts.py for the run"
            )
        payload: dict[str, Any] = json.loads(path.read_text())
        for model in payload["models"]:
            if model["name"] not in models:
                models.append(model["name"])
            for config in model["configs"]:
                solver = SOLVER_OF.get(config["solver"], config["solver"])
                if solver not in SOLVERS or config.get("output", "times") != "times":
                    continue
                if engine != "roadrunner" and config.get("jacobian") != JACOBIAN:
                    continue
                if any(
                    (c.model, c.engine, c.solver) == (model["name"], engine, solver)
                    for c in cells
                ):
                    raise SystemExit(f"{path}: {model['name']} {solver} is there twice")
                bitwise &= config.get("repeat_bitwise", True)
                if engine in CORE_HOSTS:
                    stats = config["stats"]
                    counters.setdefault((model["name"], solver), {})[engine] = tuple(
                        stats[k] for k in COUNTERS
                    )
                cells.append(
                    _cell(
                        model["name"],
                        engine,
                        solver,
                        config.get("states") or model.get("states") or 0,
                        [value * 1e3 for value in config["round_medians_s"]],
                    )
                )
    wasm = [h for h in CORE_HOSTS if h != "native"]
    same = all(len({by[h] for h in wasm if h in by}) <= 1 for by in counters.values())
    differ = [
        {
            "model": model,
            "solver": solver,
            "native_steps": by["native"][0],
            "wasm_steps": by[wasm[0]][0],
        }
        for (model, solver), by in counters.items()
        if "native" in by and wasm[0] in by and by["native"] != by[wasm[0]]
    ]
    return (
        cells,
        models,
        {
            "repeat_bitwise": bitwise,
            "same_counters_wasm": same,
            "native_counters_differ": differ,
        },
    )


def write_data(
    cells: Sequence[Cell],
    path: Path,
    measured: Mapping[str, Any],
    checks: Mapping[str, Any],
) -> None:
    """Write the cells of a run as the committed data of the page.

    Args:
        cells: The cells of the run.
        path: The data file, e.g. `bench/hosts.json`.
        measured: The record of the run (`scripts/bench_hosts.py`).
        checks: The checks of the run (`read_cells`).
    """
    payload = {
        "description": (
            "Simulation time by model, host and solver. The measured field records the "
            "run of scripts/bench_hosts.py. Each round_ms value is the median of one "
            "round in milliseconds. The tables use the median across rounds."
        ),
        "measured": dict(measured),
        "checks": dict(checks),
        "cells": [
            {
                "model": c.model,
                "states": c.states,
                "engine": c.engine,
                "solver": c.solver,
                "round_ms": list(c.rounds),
            }
            for c in cells
        ],
    }
    path.write_text(json.dumps(payload, indent=1) + "\n")


def read_data(path: Path) -> tuple[list[Cell], list[str], dict[str, Any]]:
    """Read the committed data of the page.

    Args:
        path: The data file, e.g. `bench/hosts.json`.

    Returns:
        The cells, the models in the order of the file and the whole data.

    Raises:
        ValueError: The data does not record the run which measured it, or a cell has
            fewer than two rounds.
    """
    payload: dict[str, Any] = json.loads(path.read_text())
    provenance.require(payload.get("measured"), str(path))
    cells = [
        _cell(c["model"], c["engine"], c["solver"], c["states"], c["round_ms"])
        for c in payload["cells"]
    ]
    return cells, list(dict.fromkeys(c.model for c in cells)), payload


def measured_solvers(
    by: dict[tuple[str, str, str], Cell], model: str, engines: list[str]
) -> list[str]:
    """Get the solvers of a model which every engine was measured with.

    A large model is measured with the sparse solver alone, which is what a simulator picks
    for it (`SPARSE_ONLY` of `scripts/bench_hosts.py`), so a solver which is missing for one
    engine is left out of the tables and of the figure rather than shown as a gap.

    Args:
        by: The cells by model, engine and solver.
        model: The model.
        engines: The engines which must all have the cell.

    Returns:
        The solvers, in the order of `SOLVERS`.
    """
    return [s for s in SOLVERS if all((model, e, s) in by for e in engines)]


def relative(cell: Cell, reference: Cell | None) -> float | None:
    """The time of a cell relative to sbmlsim-core native with the same solver.

    Args:
        cell: The cell.
        reference: The cell of the reference on the same model and solver, `None` where it
            was not measured.

    Returns:
        `cell.ms / reference.ms`, exactly 1 for the reference itself, `None` without a
        positive time of the reference.
    """
    if reference is None or not reference.ms > 0:
        return None
    return cell.ms / reference.ms


def geometric_mean(values: Sequence[float]) -> float:
    """The geometric mean of ratios, the mean ratios are averaged with.

    An engine at half the time of the reference on one model and at twice it on another is
    at 1, where the arithmetic mean, 1.25, would make each of the two slower than the other.

    Args:
        values: The ratios, every one positive and finite.

    Returns:
        `exp(mean(log(values)))`, exactly 1 for ratios which are all 1.

    Raises:
        ValueError: For no ratio or a ratio which is not positive and finite.
    """
    if not values:
        raise ValueError("a geometric mean needs at least one value")
    if not all(math.isfinite(v) and v > 0 for v in values):
        raise ValueError(f"a geometric mean takes positive values, not {values}")
    return math.exp(math.fsum(math.log(v) for v in values) / len(values))


def relative_means(
    cells: Sequence[Cell], models: Sequence[str]
) -> dict[str, dict[str, tuple[float, int]]]:
    """The geometric mean over the models of every time relative to the reference.

    A model enters the mean of a solver when every engine was measured on it with that solver
    (`measured_solvers`), so a model without a time of the reference is left out.

    Args:
        cells: The measured configurations.
        models: The models in order.

    Returns:
        By solver and engine, the mean and the number of models it was taken over; a solver
        no model was measured with by every engine is left out.
    """
    by = {(c.model, c.engine, c.solver): c for c in cells}
    engines = [e for e, _ in ENGINES]
    means: dict[str, dict[str, tuple[float, int]]] = {}
    for solver in SOLVERS:
        measured = [m for m in models if solver in measured_solvers(by, m, engines)]
        if not measured:
            continue
        means[solver] = {}
        for engine in engines:
            ratios = [
                relative(by[(m, engine, solver)], by.get((m, REFERENCE, solver)))
                for m in measured
            ]
            kept = [r for r in ratios if r is not None]
            if kept:
                means[solver][engine] = (geometric_mean(kept), len(kept))
    return means


def with_spread(cell: Cell) -> str:
    """The time of a cell with its spread, as the table of times gives it.

    The spread is half the interquartile range of the rounds, to one significant digit, and
    the median is rounded to the same decimal; a median without spread, which a quantized
    clock gives, keeps two significant digits.

    Args:
        cell: The cell.

    Returns:
        E.g. `0.139&nbsp;±&nbsp;0.002`, non-breaking so a cell is never wrapped.
    """
    half = (cell.q3 - cell.q1) / 2
    if not half > 0:
        return f"{cell.ms:#.2g}&nbsp;±&nbsp;0"
    # Avoid reporting floating-point clock noise as browser timing precision.
    if cell.engine == "chrome" and half < 0.0001:
        return f"{cell.ms:.4f}&nbsp;±&nbsp;&lt;0.0001"
    # the exponent of the spread as it is rounded, so 0.0096 is 0.01 and not 0.010
    decimals = max(0, -int(f"{half:.0e}".split("e")[1]))
    return f"{cell.ms:.{decimals}f}&nbsp;±&nbsp;{half:.{decimals}f}"


def tables(cells: list[Cell], models: list[str], *, times_only: bool = False) -> str:
    """Render the markdown tables of the times and of the times relative to sbmlsim-core.

    One table of all columns is cut off at the width of a page of the documentation, so the
    times and the relative times are a table each. The times carry their spread
    (`with_spread`); the relative times are the ratios of the medians to two decimals, and the
    relative table ends with the geometric mean of every solver over the models.

    Args:
        cells: The measured configurations.
        models: The models in order.
        times_only: Return the time table alone, without a heading.

    Returns:
        The requested tables, one row per model and solver.
    """
    by = {(c.model, c.engine, c.solver): c for c in cells}
    engines = [e for e, _ in ENGINES]
    out: list[str] = []
    for measure in ("ms",) if times_only else ("ms", "relative"):
        if not times_only:
            out.append(
                "### Milliseconds per simulation"
                if measure == "ms"
                else "### Relative to sbmlsim-core native with the same solver"
            )
            out.append("")
        # the engine of the wheel is the one a reader of the page runs
        out.append(
            "| model (states) | solver | "
            + " | ".join(f"**{e}**" if e == HIGHLIGHT else e for e in engines)
            + " |"
        )
        out.append("|---|---|" + "---:|" * len(engines))
        for model in models:
            for solver in measured_solvers(by, model, engines):
                states = by[(model, REFERENCE, solver)].states
                row = [f"{model}&nbsp;({states})", solver]
                for engine in engines:
                    cell = by[(model, engine, solver)]
                    if measure == "ms":
                        text = with_spread(cell)
                    else:
                        ratio = relative(cell, by.get((model, REFERENCE, solver)))
                        text = "" if ratio is None else f"{ratio:.2f}"
                    row.append(f"**{text}**" if engine == HIGHLIGHT and text else text)
                out.append("| " + " | ".join(row) + " |")
        if measure == "relative":
            for solver, of in relative_means(cells, models).items():
                count = max(n for _mean, n in of.values())
                row = [f"geometric mean of {count}", solver]
                for engine in engines:
                    text = f"{of[engine][0]:.2f}" if engine in of else ""
                    row.append(f"**{text}**" if engine == HIGHLIGHT and text else text)
                out.append("| " + " | ".join(row) + " |")
        out.append("")
    return "\n".join(out).strip()


def _thin_ticks(fig: Figure) -> None:
    """Hide the tick labels of an axis which would overlap their neighbour.

    A logarithmic axis of less than a decade gets more ticks from matplotlib
    than its width carries, so the labels are thinned after the layout, when
    their drawn width is known.

    Args:
        fig: The figure, drawn.
    """
    renderer = fig.canvas.get_renderer()
    for ax in fig.get_axes():
        kept: float | None = None
        for label in ax.xaxis.get_ticklabels():
            if not label.get_text():
                continue
            box = label.get_window_extent(renderer=renderer)
            if kept is not None and box.x0 < kept + 6.0:
                label.set_visible(False)
                continue
            kept = box.x1


def figure(cells: list[Cell], models: list[str], mode: str) -> Figure:
    """Draw the figure of one mode of the documentation.

    The two measures are two subfigures with a gap between them, each with its own heading
    and an axis label under every panel, so a time is never read as a relative time. A colour
    is an engine of the palette and a marker is a solver.

    Args:
        cells: The measured configurations.
        models: The models in order.
        mode: `light` or `dark`.

    Returns:
        The figure, a panel per model and measure.
    """
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    from matplotlib.lines import Line2D
    from matplotlib.ticker import FuncFormatter, LogLocator, NullLocator

    ink, color = INK[mode], COLORS[mode]
    by = {(c.model, c.engine, c.solver): c for c in cells}
    engines = [e for e, _ in ENGINES]
    headings = {
        "ms": "Milliseconds per simulation",
        "relative": "Relative to sbmlsim-core native",
    }
    dashes = (0, (4, 2.5))

    fig = plt.figure(figsize=(7.6, 1.5 * len(models) + 0.9), facecolor=ink["surface"])
    columns = fig.subfigures(1, 2, wspace=0.14)
    for column, measure in enumerate(("ms", "relative")):
        panel = columns[column]
        panel.set_facecolor(ink["surface"])
        panel.suptitle(
            headings[measure],
            fontsize=9.5,
            color=ink["primary"],
            y=0.995,
            fontweight="normal",
        )
        axes = panel.subplots(len(models), 1)
        for row, model in enumerate(models):
            ax = axes[row]
            ax.set_facecolor(ink["surface"])
            for spine in ("top", "right", "left"):
                ax.spines[spine].set_visible(False)
            ax.spines["bottom"].set_color(ink["grid"])
            ax.tick_params(colors=ink["secondary"], labelsize=8, length=3, width=0.8)
            ax.xaxis.grid(True, color=ink["grid"], linewidth=0.6, zorder=0)
            ax.set_axisbelow(True)
            ax.set_xscale("log")
            # a relative axis spans less than a decade on most models, so it gets the
            # steps between 1 and 2 as well
            subs = (
                (1.0, 2.0, 5.0) if measure == "ms" else (1.0, 1.5, 2.0, 3.0, 5.0, 7.0)
            )
            ax.xaxis.set_major_locator(LogLocator(base=10.0, subs=subs, numticks=12))
            ax.xaxis.set_minor_locator(NullLocator())
            ax.xaxis.set_major_formatter(FuncFormatter(_plain))
            ax.set_ylim(len(engines) - 0.5, -0.5)
            ax.set_yticks(range(len(engines)))
            ax.set_yticklabels(
                engines if column == 0 else [""] * len(engines),
                fontsize=7.5,
                color=ink["primary"],
            )
            if column == 0:
                for label in ax.get_yticklabels():
                    if label.get_text() == HIGHLIGHT:
                        label.set_fontweight("bold")
            ax.tick_params(axis="y", length=0 if column else 3)
            solvers = measured_solvers(by, model, engines)
            if measure == "relative":
                ax.axvline(
                    1.0,
                    color=ink["secondary"],
                    linewidth=1.0,
                    linestyle=dashes,
                    zorder=1,
                )
                # the medians and the ends of their whiskers
                values = [
                    end / by[(model, REFERENCE, s)].ms
                    for e in engines
                    for s in solvers
                    for end in (by[(model, e, s)].q1, by[(model, e, s)].q3)
                ]
                ax.set_xlim(min(1.0, *values) / 1.35, max(1.0, *values) * 1.35)
            if HIGHLIGHT in engines:
                # the engine of the wheel, behind the grid and the marks
                ax.axhspan(
                    engines.index(HIGHLIGHT) - 0.42,
                    engines.index(HIGHLIGHT) + 0.42,
                    color=ink["highlight"],
                    linewidth=0,
                    zorder=0,
                )
            for position, engine in enumerate(engines):
                for solver in solvers:
                    cell = by.get((model, engine, solver))
                    reference = by.get((model, REFERENCE, solver))
                    if cell is None or reference is None:
                        continue
                    scale = 1.0 if measure == "ms" else 1.0 / reference.ms
                    value = cell.ms * scale
                    # a model measured with one solver has its dot on the row of its engine
                    offset = (
                        0.0
                        if len(solvers) == 1
                        else (-0.16 if solver == "dense" else 0.16)
                    )
                    # the interquartile range of the rounds
                    xerr = [
                        [max(value - cell.q1 * scale, 0.0)],
                        [max(cell.q3 * scale - value, 0.0)],
                    ]
                    ax.errorbar(
                        value,
                        position + offset,
                        xerr=xerr,
                        marker=MARKERS[solver],
                        markersize=5.5,
                        markerfacecolor=color[engine],
                        markeredgecolor=ink["surface"],
                        markeredgewidth=1.2,
                        ecolor=color[engine],
                        elinewidth=1.2,
                        capsize=2.5,
                        capthick=1.2,
                        linestyle="none",
                        zorder=3,
                    )
            if column == 0:
                states = next(
                    (c.states for c in cells if c.model == model and c.states), 0
                )
                ax.set_ylabel(
                    f"{model}\n{states} states",
                    fontsize=8.5,
                    color=ink["primary"],
                    linespacing=1.4,
                    labelpad=10,
                )
            ax.set_xlabel(
                "ms per simulation" if measure == "ms" else RELATIVE_LABEL,
                fontsize=7.5,
                color=ink["secondary"],
                labelpad=2,
            )
        # the left column carries the engine names and the model heading
        panel.subplots_adjust(
            left=0.34 if column == 0 else 0.07,
            # room for the last tick label, which is centred on the end of its axis
            right=0.98 if column == 0 else 0.95,
            hspace=0.85,
            top=0.94,
            bottom=0.1,
        )
    handles = [
        Line2D(
            [],
            [],
            marker=MARKERS[solver],
            markersize=5.5,
            markerfacecolor=ink["secondary"],
            markeredgecolor=ink["surface"],
            markeredgewidth=1.2,
            linestyle="none",
            label=f"{solver} solver",
        )
        for solver in SOLVERS
    ]
    handles.append(
        Line2D(
            [],
            [],
            color=ink["secondary"],
            linewidth=1.0,
            linestyle=dashes,
            label=REFERENCE_LABEL,
        )
    )
    handles.append(
        Line2D(
            [],
            [],
            color=ink["secondary"],
            linewidth=1.2,
            marker="|",
            markersize=5,
            markeredgewidth=1.2,
            label="interquartile range of the rounds",
        )
    )
    legend = fig.legend(
        handles=handles,
        loc="lower center",
        ncol=2,
        frameon=False,
        fontsize=8,
        labelcolor=ink["primary"],
        bbox_to_anchor=(0.5, 0.0),
    )
    legend.set_zorder(5)
    fig.canvas.draw()
    _thin_ticks(fig)
    return fig


def _markdown_list(items: Sequence[str]) -> str:
    """Join the items of a sentence.

    Args:
        items: The items, at least one.

    Returns:
        `a`, `a and b` or `a, b and c`.
    """
    return items[0] if len(items) == 1 else ", ".join(items[:-1]) + " and " + items[-1]


def version_part(data: Mapping[str, Any]) -> str:
    """The line under the title of the page: what was measured, where and with what.

    Args:
        data: The data of the page (`read_data`).

    Returns:
        The markdown paragraph.
    """
    measured = data["measured"]
    host = measured["host"]
    tools = measured["tools"]
    distribution = tools.get("libroadrunner", tools["roadrunner"])
    backend = measured.get("native_backend")
    native = f" ({backend.upper()})" if backend else ""
    job = measured.get("slurm_job_id")
    location = f"Slurm job {job} ran on " if job else ""
    python = (
        f" with Python {tools['python']} and NumPy {tools['numpy']}"
        if "python" in tools and "numpy" in tools
        else ""
    )
    return (
        f"**{provenance.build_markdown(measured)}{native} and "
        f"RoadRunner (libroadrunner {distribution})**{python}.\n\n"
        f"Measured on {provenance.day(measured)}. {location}"
        f"{provenance.cpu_name(measured)} ({host['os']}, {host['kernel']}). "
        f"The one-minute load average ranged from {provenance.load_range(measured)}. "
        f"Node.js {tools['node']} and headless Chrome {tools['chrome']} ran "
        f"`engine.wasm` from {measured['runtime']['origin'].replace('npm ', 'npm package ')}."
    )


def caption_part(data: Mapping[str, Any]) -> str:
    """The caption of the figure: what a cell and its whiskers are.

    Args:
        data: The data of the page (`read_data`).

    Returns:
        The markdown paragraph.
    """
    measured = data["measured"]
    checks = data.get("checks", {})
    text = (
        f"Every cell is the median of {measured['rounds']} rounds, each the median of "
        f"{measured['reps']} timed simulations after {measured['warmups']} "
        f"warm-up{'s' if measured['warmups'] != 1 else ''}. The whiskers span the "
        "interquartile range of the round medians (25th to 75th percentile), and the table "
        "of times gives the median ± half that range."
    )
    if checks.get("repeat_bitwise"):
        text += " The sbmlsim-core hosts reproduced their own outputs bit for bit within each round."
    if checks.get("same_counters_wasm"):
        differ = checks.get("native_counters_differ", [])
        if not differ:
            text += " Integrator counters matched across all three sbmlsim-core hosts."
        else:
            where = _markdown_list(
                [
                    f"{d['model']} ({d['solver']}, {d['native_steps']} steps against "
                    f"{d['wasm_steps']})"
                    for d in differ
                ]
            )
            text += (
                " Node and Chrome had identical integrator counters. Native counters "
                f"differed for {where}."
            )
    return text


def parts(
    cells: list[Cell], models: list[str], data: Mapping[str, Any]
) -> dict[str, str]:
    """The generated parts of the page, by the name of their marker.

    Args:
        cells: The measured configurations.
        models: The models in order.
        data: The data of the page.

    Returns:
        The markdown of every part.
    """
    local_cells, local_models, _ = read_data(LOCAL_DATA)
    return {
        "local": tables(local_cells, local_models, times_only=True),
        "version": version_part(data),
        "caption": caption_part(data),
        "tables": tables(cells, models),
    }


def render_page(page: str, generated: Mapping[str, str]) -> str:
    """Put the generated parts into the page.

    Args:
        page: The markdown of the page, with the markers of every part.
        generated: The parts (`parts`).

    Returns:
        The page with every part between its markers.

    Raises:
        ValueError: The page lacks the markers of a part.
    """
    for name, text in generated.items():
        source = LOCAL_DATA if name == "local" else DATA
        begin = MARKER.format(source.name, name)
        head, found, rest = page.partition(begin)
        _old, end, tail = rest.partition(END)
        if not found or not end:
            raise ValueError(f"the page lacks the markers {begin!r} and {END!r}")
        page = f"{head}{begin}\n{text}\n{END}{tail}"
    return page


def main() -> int:
    """Write the data, the page and the figures.

    Returns:
        The exit code, 0, or 1 for `--check` of a page which is not the one of its data.
    """
    parser = argparse.ArgumentParser(
        description=__doc__.splitlines()[0],
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "run",
        type=Path,
        nargs="?",
        help="the prefix of the JSON files of a run (scripts/bench_hosts.py), written into "
        "--data; without it the page and the figures are drawn from --data",
    )
    parser.add_argument(
        "--data-only",
        action="store_true",
        help="save a supplementary run without changing the page",
    )
    parser.add_argument(
        "--prepared", type=Path, help="prepared.json for the measured models"
    )
    parser.add_argument("--out", type=Path, default=ROOT / "docs" / "images")
    parser.add_argument("--data", type=Path, default=DATA, help="the data of the page")
    parser.add_argument("--page", type=Path, default=PAGE)
    parser.add_argument(
        "--check", action="store_true", help="only check that the page is the data's"
    )
    arguments = parser.parse_args()

    if arguments.data_only and (arguments.run is None or arguments.data == DATA):
        parser.error("--data-only requires a run and a separate --data file")
    if arguments.run is not None:
        cells, models, checks = read_cells(arguments.run)
        record = arguments.run.with_name(f"{arguments.run.name}-measured.json")
        if not record.exists():
            raise SystemExit(f"{record} is missing, see scripts/bench_hosts.py")
        measured = json.loads(record.read_text(encoding="utf-8"))
        provenance.require(measured, str(record))
        native_file = record.with_name(f"{arguments.run.name}-native.json")
        native = json.loads(native_file.read_text(encoding="utf-8"))
        measured["suite"] = Path(native["models_file"]).name
        if native["host"] in ("native-jit", "native-c"):
            measured["native_backend"] = native["host"].removeprefix("native-")
        if arguments.prepared:
            inputs = json.loads(arguments.prepared.read_text(encoding="utf-8"))
            measured["models"] = {name: inputs[name] for name in models}
        for name in ("repeat_bitwise", "same_counters_wasm"):
            if not checks[name]:
                raise SystemExit(f"the check {name} of the run failed")
        write_data(cells, arguments.data, measured, checks)
        print(f"wrote {arguments.data}")
        if arguments.data_only:
            return 0
    cells, models, data = read_data(arguments.data)
    page = arguments.page.read_text(encoding="utf-8")
    rendered = render_page(page, parts(cells, models, data))
    if arguments.check:
        if rendered != page:
            print(
                f"{arguments.page} is not the page of {arguments.data}", file=sys.stderr
            )
            return 1
        return 0
    if rendered != page:
        arguments.page.write_text(rendered, encoding="utf-8")
        print(f"wrote {arguments.page}")
    arguments.out.mkdir(parents=True, exist_ok=True)
    import matplotlib.pyplot as plt

    for mode in ("light", "dark"):
        fig = figure(cells, models, mode)
        path = arguments.out / f"benchmark-hosts-{mode}.png"
        fig.savefig(path, dpi=200, facecolor=fig.get_facecolor())
        plt.close(fig)
        print(f"wrote {path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
