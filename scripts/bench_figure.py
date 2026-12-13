# /// script
# requires-python = ">=3.14,<3.15"
# dependencies = [
#     "matplotlib>=3.10",
# ]
# ///
"""The tables and the figure of the benchmark of the hosts against roadrunner.

    uv run scripts/bench_figure.py target/bench/sb --out docs/images   # a new run
    uv run scripts/bench_figure.py bench/hosts.json --out docs/images  # the committed one

A run of `bench/sbmlsim.toml` writes one JSON file per engine, `<prefix>-roadrunner.json` and
one per host (`scripts/roadrunner_reference.py` and `sbmlsim-core bench`, see
`bench/SBMLSIM.md`). Given that prefix, the script writes the cells of the run into the
committed data of the page (`--data`, `bench/hosts.json`: the median of every model, engine
and solver with the medians of its rounds); given the data file, it reads it. Either way it
writes the markdown tables of `docs/benchmarks.md` on stdout and the figure of the page as two
files, one for each mode of the documentation (`--out`, `benchmark-hosts-light.png` and
`-dark.png`). A new measurement is a run of the benchmark, a run of this script on its prefix
and a commit of the data, the tables and the figures; the figures are drawn again from the
committed data alone.

Every time is also reported relative to sbmlsim-core, the native engine of the wheel with the
same solver on the same model (`relative`), so `native` is exactly 1 and every other engine
reads as so many times its time; the means over the models are geometric (`geometric_mean`),
the mean of ratios.

The figure is a panel per model, a row per engine and a logarithmic axis, the dot of the median
of a configuration of a solver. The left column of panels is the time of one simulation and
the right one the time relative to sbmlsim-core native, with a dashed line at 1 where it is.
Every panel holds every engine in the order of the tables, so a row is one engine across the
whole figure. The colour of a dot is its engine in the palette of sbmlsim-compare
(`ENGINE_COLORS`), so the four hosts of sbmlsim-core share its blue and roadrunner has its own
colour, and identity is the label of the row and not the colour alone; the marker is the
solver.
"""

from __future__ import annotations

import argparse
import json
import math
from collections.abc import Sequence
from pathlib import Path
from typing import TYPE_CHECKING, Any, NamedTuple

if TYPE_CHECKING:
    from matplotlib.figure import Figure

#: The engines of the tables and of the figure, in order, by the suffix of their file.
ENGINES: tuple[tuple[str, str], ...] = (
    ("native", "native"),
    ("node", "node"),
    ("chrome", "chrome"),
    ("wasmtime", "wasmtime"),
    ("roadrunner", "roadrunner"),
)

# the engine of the wheel, which the tables and the figure mark and every time is relative to
HIGHLIGHT: str = "native"

#: The engine every time is taken relative to: sbmlsim-core, natively, as the wheel runs it.
REFERENCE: str = HIGHLIGHT

#: The label of the line at 1 of the times relative to the reference.
REFERENCE_LABEL: str = "sbmlsim-core native = 1"

#: The label of the axis of a time relative to the reference.
RELATIVE_LABEL: str = "time relative to sbmlsim-core native"

#: The committed data of the page, the cells of the run it shows.
DATA: Path = Path("bench/hosts.json")

#: The solvers of a model, in the order they are drawn and tabulated: `sparse` is the sparse
#: direct solver of the engine (`crates/sparse-lu`), `klu` the one of the measurements made
#: before it replaced KLU of SuiteSparse (the committed `bench/hosts.json`).
SOLVERS: tuple[str, ...] = ("dense", "sparse", "klu")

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

#: The engine of the palette every row of the figure is, the four hosts all sbmlsim-core.
ENGINE_OF: dict[str, str] = {
    "native": "core",
    "node": "core",
    "chrome": "core",
    "wasmtime": "core",
    "roadrunner": "roadrunner",
}

#: The colour of a row of the figure in a mode, by its engine in the palette.
COLORS: dict[str, dict[str, str]] = {
    mode: {row: ENGINE_COLORS[engine][mode] for row, engine in ENGINE_OF.items()}
    for mode in ("light", "dark")
}

MARKERS: dict[str, str] = {"dense": "o", "sparse": "D", "klu": "D"}

INK: dict[str, dict[str, str]] = {
    "light": {
        "surface": "#ffffff",
        "primary": "#0b0b0b",
        "secondary": "#52514e",
        "grid": "#dededc",
        "highlight": "#f1f4f9",
    },
    "dark": {
        "surface": "#1a1a19",
        "primary": "#f0efec",
        "secondary": "#c3c2b7",
        "grid": "#3a3a38",
        "highlight": "#232529",
    },
}


def _plain(value: float, _position: int = 0) -> str:
    """Format a tick of a logarithmic axis as a plain number.

    Args:
        value: The value of the tick.
        _position: The position matplotlib passes and the formatter ignores.

    Returns:
        The number to two significant digits and without an exponent, e.g. `0.02`.
    """
    if value <= 0:
        return ""
    return f"{value:.2g}"


class Cell(NamedTuple):
    """One measured configuration of a model.

    Attributes:
        model: The model.
        engine: The engine, a host of sbmlsim-core or roadrunner.
        solver: The linear solver.
        ms: The median of the rounds, milliseconds.
        states: The states of the model.
        low: The smallest median of a round, `ms` without rounds.
        high: The largest median of a round, `ms` without rounds.
        rounds: The medians of the rounds, milliseconds, empty where they were not kept.
    """

    model: str
    engine: str
    solver: str
    ms: float
    states: int
    low: float
    high: float
    rounds: tuple[float, ...] = ()


def _cell(
    model: str,
    engine: str,
    solver: str,
    ms: float,
    states: int,
    rounds: Sequence[float],
) -> Cell:
    """Make the cell of a median and the medians of its rounds.

    Args:
        model: The model.
        engine: The engine.
        solver: The linear solver.
        ms: The median, milliseconds.
        states: The states of the model.
        rounds: The medians of the rounds, milliseconds, empty where they were not kept.

    Returns:
        The cell, its spread the smallest and largest round.
    """
    return Cell(
        model=model,
        engine=engine,
        solver=solver,
        ms=ms,
        states=states,
        low=min(rounds) if rounds else ms,
        high=max(rounds) if rounds else ms,
        rounds=tuple(rounds),
    )


def read_cells(prefix: Path) -> tuple[list[Cell], list[str]]:
    """Read every measured configuration of a run of the benchmark.

    Args:
        prefix: The path the files share, e.g. `target/bench/sb`.

    Returns:
        The cells and the models in the order of the files.

    Raises:
        SystemExit: A file of an engine is missing.
    """
    cells: list[Cell] = []
    models: list[str] = []
    for engine, suffix in ENGINES:
        path = prefix.with_name(f"{prefix.name}-{suffix}.json")
        if not path.exists():
            raise SystemExit(f"{path} is missing, see bench/SBMLSIM.md for the run")
        payload: dict[str, Any] = json.loads(path.read_text())
        for model in payload["models"]:
            if model["name"] not in models:
                models.append(model["name"])
            for config in model["configs"]:
                if config["solver"] not in SOLVERS:
                    continue
                rounds = [value * 1e3 for value in config.get("round_medians_s") or []]
                cells.append(
                    _cell(
                        model["name"],
                        engine,
                        config["solver"],
                        config["median_s"] * 1e3,
                        config.get("states") or model.get("states") or 0,
                        rounds,
                    )
                )
    return cells, models


def write_data(cells: Sequence[Cell], path: Path, measured: str) -> None:
    """Write the cells of a run as the committed data of the page.

    Args:
        cells: The cells of the run.
        path: The data file, e.g. `bench/hosts.json`.
        measured: When and with what the run was measured, for a reader of the file.
    """
    payload = {
        "description": (
            "The medians of one simulation of every model of bench/sbmlsim.toml on "
            "every host, in milliseconds, which scripts/bench_figure.py draws the "
            "figure and writes the tables of docs/benchmarks.md from. A cell is a "
            "model, a host and a solver; `round_ms` are the medians of its rounds, "
            "which the whiskers of the figure span, empty where they were not kept."
        ),
        "measured": measured,
        "cells": [
            {
                "model": c.model,
                "states": c.states,
                "engine": c.engine,
                "solver": c.solver,
                "ms": c.ms,
                "round_ms": list(c.rounds),
            }
            for c in cells
        ],
    }
    path.write_text(json.dumps(payload, indent=1) + "\n")


def read_data(path: Path) -> tuple[list[Cell], list[str]]:
    """Read the committed data of the page.

    Args:
        path: The data file, e.g. `bench/hosts.json`.

    Returns:
        The cells and the models in the order of the file.
    """
    payload: dict[str, Any] = json.loads(path.read_text())
    cells = [
        _cell(c["model"], c["engine"], c["solver"], c["ms"], c["states"], c["round_ms"])
        for c in payload["cells"]
    ]
    return cells, list(dict.fromkeys(c.model for c in cells))


def measured_solvers(
    by: dict[tuple[str, str, str], Cell], model: str, engines: list[str]
) -> list[str]:
    """Get the solvers of a model which every engine was measured with.

    A large model is measured with KLU alone, which is what a simulator picks for it (dense is
    5.9 s against 0.070 s on the perfusion model), so a solver which is missing for one engine
    is left out of the tables and of the figure rather than shown as a gap.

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


def tables(cells: list[Cell], models: list[str]) -> str:
    """Render the markdown tables of the times and of the times relative to sbmlsim-core.

    One table of ten columns is cut off at the width of a page of the documentation, so the
    times and the relative times are a table each; the relative table ends with the geometric
    mean of every solver over the models.

    Args:
        cells: The measured configurations.
        models: The models in order.

    Returns:
        The two tables, with the heading of each, one row per model and solver.
    """
    by = {(c.model, c.engine, c.solver): c for c in cells}
    engines = [e for e, _ in ENGINES]
    means = relative_means(cells, models)
    out: list[str] = []
    for measure in ("ms", "relative"):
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
                        text = f"{cell.ms:.3g}"
                    else:
                        ratio = relative(cell, by.get((model, REFERENCE, solver)))
                        text = "" if ratio is None else f"{ratio:.3g}"
                    row.append(f"**{text}**" if engine == HIGHLIGHT and text else text)
                out.append("| " + " | ".join(row) + " |")
        if measure == "relative":
            for solver, of in means.items():
                count = max(n for _mean, n in of.values())
                row = [f"geometric mean of {count}", solver]
                for engine in engines:
                    text = f"{of[engine][0]:.3g}" if engine in of else ""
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
            if kept is not None and box.x0 < kept + 3.0:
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
            fontweight="medium",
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
                values = [
                    by[(model, e, s)].ms / by[(model, REFERENCE, s)].ms
                    for e in engines
                    for s in solvers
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
                    # the spread of the rounds, where the data keeps them
                    xerr = (
                        [
                            [max(value - cell.low * scale, 0.0)],
                            [max(cell.high * scale - value, 0.0)],
                        ]
                        if cell.rounds
                        else None
                    )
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
            right=0.98,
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
    legend = fig.legend(
        handles=handles,
        loc="lower center",
        ncol=3,
        frameon=False,
        fontsize=8,
        labelcolor=ink["primary"],
        bbox_to_anchor=(0.5, 0.0),
    )
    legend.set_zorder(5)
    fig.canvas.draw()
    _thin_ticks(fig)
    return fig


def main() -> None:
    """Write the tables on stdout and the figures into the output directory."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "source",
        type=Path,
        help="the prefix of the JSON files of a run, or the data file of the page",
    )
    parser.add_argument("--out", type=Path, default=Path("docs/images"))
    parser.add_argument(
        "--data", type=Path, default=DATA, help="the data file a run is written into"
    )
    parser.add_argument(
        "--measured",
        default="",
        help="when and with what a run was measured, written into the data file",
    )
    arguments = parser.parse_args()

    if arguments.source.suffix == ".json":
        cells, models = read_data(arguments.source)
    else:
        cells, models = read_cells(arguments.source)
        write_data(cells, arguments.data, arguments.measured)
        print(f"wrote {arguments.data}\n")
    print(tables(cells, models))
    arguments.out.mkdir(parents=True, exist_ok=True)
    import matplotlib.pyplot as plt

    for mode in ("light", "dark"):
        fig = figure(cells, models, mode)
        path = arguments.out / f"benchmark-hosts-{mode}.png"
        fig.savefig(path, dpi=200, facecolor=fig.get_facecolor())
        plt.close(fig)
        print(f"\nwrote {path}")


if __name__ == "__main__":
    main()
