"""The fixture of the population panels in JavaScript, `population.json`.

The trees of the scalars of a population panel and what sbmlsim gives for them, which
`js/test/evaluate.test.mjs` holds `evaluate` of `js/panels.mjs` to: every case is a tree of
`sbmlsim.simulator.formula.scalar_tree` (the scalars of the toy population of sbmlsim,
`examples/panels/population.py`, and the ICG classifier of the spec of the population panels) or
a random tree of the knobs, the flags, the draws, the earlier scalars and the reductions `at`,
`max`, `min`, `loglinear_intercept` and `loglinear_slope` of the curves, with the values of
`scalar_values`, the reference of the browser, for every patient of its scope.

A scope is `{"times", "knobs", "known", "curves", "draws", "scalars"}`: the output times of the
run (one of them twice at a change in the scope `change`), the number of every knob and the flag
of every optional knob, the curves by selection as one row of values per patient, a value which
is `NaN` written `null`, as a run delivers it (a failed patient is a row of `null`), and the
draws and the earlier scalars by name, one value per patient. A case is `{"name", "scope",
"tree", "result"}`, the result one value per patient. A double which JSON cannot hold is
`{"$": "nan"}`, `{"$": "inf"}` or `{"$": "-inf"}`, every other number is written by `repr`, so
it reads back as the double it was, `-0.0` included, the encoding of `make_stats.py`.

The fixture also holds the summaries of a sample which `js/test/summary.test.mjs` holds
`boxStats` and `histogram` of `js/summary.mjs` to: a case of `summary` is `{"name", "values",
"box", "histogram"}`, the sample (non-finite values tagged), `box` the statistics of
`box_stats(values, whis)` of `sbmlsim.sensitivity.plots` for every `whis` of `WHISKERS` by its
`repr`, and `histogram` the edges and counts of `histogram(values, bins)` for every number of
bins of `BINS` by its `repr`, `null` for a sample without a finite value.

The fixture is committed; it is written in the environment of a checkout of sbmlsim which has
the population panels, from its root (the toy is a module of its `examples`):

    cd ~/git/sbmlsim && uv run --no-sync python ~/git/sbmlsim-core/js/test/fixtures/make_population.py
"""

import json
import math
import sys
from pathlib import Path
from typing import Any

import numpy as np

sys.path.insert(0, str(Path.cwd()))

from examples.panels.population import RISK, TIMES
from sbmlsim.sensitivity.plots import box_stats, histogram
from sbmlsim.simulator.formula import (
    ScalarScope,
    scalar_tree,
    scalar_values,
)

HERE = Path(__file__).resolve().parent

#: the ICG classifier of the spec of the population panels, the probability of a liver failure
#: after a resection from the retention at 15 min, with the coefficients of the spec
A, C, BIG_A, BIG_B = (
    -24.598681860905426,
    1.736028453025909,
    -0.6900440637259828,
    -1.315540286304538,
)
CLASSIFIER = f"1/(1 + exp({BIG_A}*({A}*R15^2 + {C}) + {BIG_B}))"

#: the numbers of a random tree, finite as every number of a tree of a bundle
NUMBERS = (0.0, -0.0, 1.0, -2.5, 3.0, 0.1, 15.0, 1e300)

#: the functions a random tree ends in, applied once at its root, so a function of the math
#: library of the page is compared within its units in the last place and never decides a
#: comparison or a condition
ROOT_FUNCTIONS = (
    "exp",
    "log",
    "log10",
    "sqrt",
    "abs",
    "sign",
    "tanh",
    "minimum",
    "maximum",
)


def encode(value: Any) -> Any:
    """A value of python as JSON: arrays as nested lists, non-finite floats tagged."""
    if isinstance(value, np.ndarray):
        return encode(value.tolist())
    if isinstance(value, (np.floating, np.integer, np.bool_)):
        return encode(value.item())
    if isinstance(value, dict):
        return {key: encode(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [encode(item) for item in value]
    if isinstance(value, float) and not math.isfinite(value):
        return {"$": "nan" if math.isnan(value) else ("inf" if value > 0 else "-inf")}
    return value


def encode_curve(rows: np.ndarray) -> list[list[Any]]:
    """The rows of a curve, a `NaN` as `null` as a run delivers it, other non-finite tagged."""
    return [
        [None if math.isnan(v) else encode(float(v)) for v in row]
        for row in rows.tolist()
    ]


def toy_curves(
    times: np.ndarray, rng: np.random.Generator, patients: int
) -> np.ndarray:
    """The concentration of the dye of every patient: a rise to 2 min and a decay after it.

    The last patients are the edges: a failed patient (`NaN` in every row), one with a `NaN`
    and a zero in the window of the log-linear line, and one with fewer than 3 positive rows in
    the window.
    """
    peak = rng.lognormal(0.0, 0.3, patients)
    k = rng.uniform(0.05, 0.4, patients)
    rise = np.minimum(times / 2.0, 1.0)
    decay = np.exp(-k[:, None] * np.maximum(times - 2.0, 0.0))
    c = peak[:, None] * rise[None, :] * decay
    c[-3, :] = np.nan
    window = (times >= 2.0) & (times <= 15.0)
    columns = np.flatnonzero(window)
    c[-2, columns[1]] = np.nan
    c[-2, columns[3]] = 0.0
    c[-1, columns[2:]] = -0.0
    return c


def scopes(rng: np.random.Generator) -> dict[str, dict[str, Any]]:
    """The scopes of the cases as arrays, see the module docstring."""
    toy_times = np.asarray(TIMES, dtype=float)
    patients = 12
    toy = {
        "times": toy_times,
        "knobs": {"bw": 75.0, "age": 50.0, "liver_volume": 1500.0, "resection": 0.5},
        "known": {"liver_volume": 1.0},
        "curves": {"C": toy_curves(toy_times, rng, patients)},
        "draws": {
            "FUPTAKE": rng.lognormal(0.0, 0.25, patients),
            "PVKG": 40.0 * rng.lognormal(0.0, 0.1, patients),
            "LIVVOLKG": rng.normal(20.0, 4.0, patients),
            "LIVBFKG": rng.normal(20.0, 5.0, patients),
        },
        "scalars": {},
    }
    # a run whose changes at 5 and 15 are two rows each, the state before and after the change
    change_times = np.array([0.0, 1.0, 2.0, 5.0, 5.0, 8.0, 10.0, 15.0, 15.0, 20.0])
    patients = 10
    c = rng.uniform(0.5, 4.0, (patients, change_times.size))
    c[:, 4] += 3.0
    c[:, 8] += 1.5
    c[0, :] = np.nan
    c[1, 2] = np.nan
    c[2, :] = -1.0
    c[2, [1, 6]] = [-0.0, 0.0]  # a zero extreme of both signs
    c[3, :] = -0.0  # every row a negative zero
    d = rng.normal(0.0, 2.0, (patients, change_times.size))
    d[4, 3] = np.inf
    d[5, :] = np.nan
    change = {
        "times": change_times,
        "knobs": {"a": 0.5, "b": 0.0, "c": -3.0},
        "known": {"a": 0.0, "c": 1.0},
        "curves": {"C": c, "D": d},
        "draws": {
            "u": np.array(
                [0.0, -1.0, 2.0, np.nan, np.inf, -0.0, 0.5, -np.inf, 3.0, 1e-300]
            ),
            "v": rng.normal(size=patients),
        },
        "scalars": {"s": rng.uniform(-1.0, 1.0, patients)},
    }
    return {"toy": toy, "change": change}


def scope_of(values: dict[str, Any]) -> ScalarScope:
    """The scope of `scalar_values` of a scope of the fixture."""
    return ScalarScope(
        times=values["times"],
        curves=values["curves"],
        knobs=values["knobs"],
        known=values["known"],
        draws=values["draws"],
        scalars=values["scalars"],
    )


def random_tree(rng: np.random.Generator, depth: int, leaves: list[Any]) -> Any:
    """A random tree of arithmetic, comparisons, logic and piecewise over the leaves."""
    if depth == 0 or rng.random() < 0.2:
        if rng.random() < 0.3:
            return float(NUMBERS[int(rng.integers(len(NUMBERS)))])
        return leaves[int(rng.integers(len(leaves)))]
    kind = int(rng.integers(6))
    if kind == 0:
        return ["neg", random_tree(rng, depth - 1, leaves)]
    if kind == 4:
        return ["!", random_tree(rng, depth - 1, leaves)]
    if kind == 5:
        count = 2 * int(rng.integers(3)) + 1
        return [
            "piecewise",
            *(random_tree(rng, depth - 1, leaves) for _ in range(count)),
        ]
    operators = (
        ("+", "-", "*", "/"),
        ("<", "<=", ">", ">=", "==", "!="),
        ("&&", "||"),
    )[kind - 1]
    operator = operators[int(rng.integers(len(operators)))]
    return [
        operator,
        random_tree(rng, depth - 1, leaves),
        random_tree(rng, depth - 1, leaves),
    ]


def random_reduction(
    rng: np.random.Generator, values: dict[str, Any], leaves: list[Any]
) -> Any:
    """A random reduction `at`, `max` or `min` of a tree of the curves and the values of a patient."""
    x = random_tree(rng, 3, leaves + [["sel", name] for name in values["curves"]] * 3)
    kind = int(rng.integers(3))
    if kind == 0:
        times = sorted(set(values["times"].tolist()))
        return ["at", x, float(times[int(rng.integers(len(times)))])]
    return ["max" if kind == 1 else "min", x]


def random_loglinear(
    rng: np.random.Generator, values: dict[str, Any], leaves: list[Any]
) -> Any:
    """A random log-linear line of a tree of the curves, the root of its tree.

    The closed form of the line cancels, so the page computes it within a relative 1e-12 of
    numpy and not to the bit; at the root of its tree, no comparison or condition reads it. Its
    `x` is a curve, or a curve times the magnitude of a random tree, so it varies over the rows;
    the lines of a constant `x` are the cases of the scopes `flat` and `flat_hours`
    (`flat_cases`).
    """
    curve = [["sel", name] for name in values["curves"]][
        int(rng.integers(len(values["curves"])))
    ]
    if rng.random() < 0.6:
        tree = random_tree(
            rng, 3, leaves + [["sel", name] for name in values["curves"]] * 3
        )
        x = ["*", curve, ["fn", "abs", tree]]
    else:
        x = curve
    times = sorted(set(values["times"].tolist()))
    t0, t1 = sorted(rng.choice(times, 2, replace=False).tolist())
    name = "loglinear_intercept" if rng.random() < 0.5 else "loglinear_slope"
    return [name, x, float(t0), float(t1)]


def random_cases(
    name: str, values: dict[str, Any], rng: np.random.Generator, count: int
) -> list[Any]:
    """Random trees of a scope: of the values of a patient, with reductions, ending in a function."""
    leaves: list[Any] = [
        *(["knob", k] for k in values["knobs"]),
        *(["known", k] for k in values["known"]),
        *(["draw", k] for k in values["draws"]),
        *(["scalar", k] for k in values["scalars"]),
    ]
    trees = []
    for k in range(count // 4):
        trees.append((f"{name}/loglinear/{k}", random_loglinear(rng, values, leaves)))
    for k in range(count):
        reductions = [random_reduction(rng, values, leaves) for _ in range(2)]
        tree = random_tree(rng, 4, leaves + reductions)
        if k % 4 == 3:
            function = ROOT_FUNCTIONS[int(rng.integers(len(ROOT_FUNCTIONS)))]
            if function in ("minimum", "maximum"):
                tree = ["fn", function, tree, random_tree(rng, 2, leaves + reductions)]
            else:
                tree = ["fn", function, tree]
        elif k % 4 == 2:
            tree = ["^", tree, random_tree(rng, 2, leaves)]
        trees.append((f"{name}/random/{k}", tree))
    return trees


#: the values of the constant curves of the scopes `flat` and `flat_hours`, one per patient
FLAT_VALUES = (3.0, 7.3, 1e5, 0.5, 1e-3, 1.0, 2.0, 42.0)

#: the edges of the power, IEEE `pow` (C99 Annex F): the base and the exponent of a patient
POWER_EDGES = (
    (-np.inf, 0.5),
    (-0.0, 0.5),
    (0.0, 0.5),
    (0.0, -1.0),
    (-0.0, -1.0),
    (-2.0, 0.5),
    (-8.0, 1.0 / 3.0),
    (np.nan, 0.0),
    (np.inf, 0.0),
    (-3.0, -0.0),
    (1.0, np.nan),
    (1.0, np.inf),
    (-1.0, np.inf),
    (-1.0, -np.inf),
    (np.inf, -0.5),
    (-np.inf, 3.0),
    (-np.inf, -3.0),
    (-0.0, 3.0),
    (4.0, 0.5),
    (2.0, 10.0),
)


def flat_scopes() -> dict[str, dict[str, Any]]:
    """The scopes of the constant curves and of the edges of the power, without random numbers.

    `flat` has the times of the toy in minutes and `flat_hours` the same times in hours, where
    the noise of the slope of a constant line is larger by the factor of the times; `power` has
    a base and an exponent per patient, and a curve of the base in every row.
    """
    minutes = np.asarray(TIMES, dtype=float)
    patients = len(FLAT_VALUES)
    curve = np.repeat(np.array(FLAT_VALUES)[:, None], minutes.size, axis=1)
    flat = {
        "times": minutes,
        "knobs": {"k": 2.0},
        "known": {},
        "curves": {"F": curve},
        "draws": {"w": np.linspace(0.5, 4.0, patients)},
        "scalars": {},
    }
    bases = np.array([base for base, _ in POWER_EDGES])
    power = {
        "times": np.array([0.0, 1.0, 2.0]),
        "knobs": {"half": 0.5},
        "known": {},
        "curves": {"B": np.repeat(bases[:, None], 3, axis=1)},
        "draws": {"u": bases, "e": np.array([e for _, e in POWER_EDGES])},
        "scalars": {},
    }
    return {
        "flat": flat,
        "flat_hours": {**flat, "times": minutes / 60.0},
        "power": power,
    }


def flat_cases() -> list[tuple[str, str, Any]]:
    """The lines of the constant curves in minutes and in hours, and the edges of the power."""
    cases = []
    for scope, (t0, t1) in (("flat", (2.0, 15.0)), ("flat_hours", (2.0 / 60.0, 0.25))):
        for x in (["sel", "F"], ["*", ["sel", "F"], ["draw", "w"]]):
            for name in ("loglinear_slope", "loglinear_intercept"):
                cases.append((f"{scope}/{name}/{x}", scope, [name, x, t0, t1]))
        cases.append(
            (f"{scope}/whole", scope, ["loglinear_slope", ["sel", "F"], 0.0, t1])
        )
    for tree in (
        ["^", ["draw", "u"], ["draw", "e"]],
        ["^", ["draw", "u"], 0.5],
        ["^", ["draw", "u"], ["knob", "half"]],
        ["max", ["^", ["sel", "B"], 0.5]],
        ["min", ["^", ["sel", "B"], ["draw", "e"]]],
        ["at", ["^", ["sel", "B"], ["draw", "e"]], 2.0],
    ):
        cases.append((f"power/{tree}", "power", tree))
    return cases


#: the lengths of the whiskers of the box cases, in interquartile ranges, 1.5 the default
WHISKERS = (1.5, 0.0, 0.5, 3.0)

#: the numbers of bins of the histogram cases, 20 the default
BINS = (1, 2, 3, 7, 20, 49, 100)

#: the numbers of bins whose inner edges over `0.1 .. 0.7` the samples `edges/<bins>` sit on
EDGE_BINS = (3, 7, 20, 49, 100)

#: the sizes of the random samples, so the index of a quartile falls on every fraction
SIZES = (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 17, 50, 99, 100, 101, 256, 300)


def summary_samples(rng: np.random.Generator) -> list[tuple[str, np.ndarray]]:
    """The samples of the summary cases: random, tied, constant, non-finite and on the edges."""
    samples: list[tuple[str, np.ndarray]] = []
    for n in SIZES:
        samples.append((f"normal/{n}", rng.normal(3.0, 2.0, n)))
        samples.append((f"lognormal/{n}", rng.lognormal(0.0, 1.5, n)))
        samples.append((f"ties/{n}", rng.integers(0, 5, n).astype(float)))
    # a heavy tail, outliers on both sides
    tail = rng.standard_t(2.0, 200)
    tail[:3] = [40.0, -35.0, 120.0]
    samples.append(("tail", tail))
    # a constant sample: IQR 0, whiskers at the quartiles, no outliers, edges lo - 0.5 .. hi + 0.5
    samples.append(("constant", np.full(17, 2.5)))
    samples.append(("constant/with-outliers", np.array([2.5] * 12 + [1.0, 9.0])))
    samples.append(("constant/tiny", np.full(5, 1e-300)))
    samples.append(("constant/negative", np.full(4, -7.25)))
    samples.append(("single", np.array([4.2])))
    samples.append(("single/zero", np.array([0.0])))
    samples.append(("single/negative-zero", np.array([-0.0])))
    # non-finite values are left out
    mixed = rng.normal(0.0, 1.0, 40)
    mixed[[2, 9, 17, 30]] = [np.nan, np.inf, -np.inf, np.nan]
    samples.append(("non-finite", mixed))
    samples.append(("non-finite/one-left", np.array([np.nan, np.inf, 6.0, -np.inf])))
    samples.append(("non-finite/none-left", np.array([np.nan, np.inf, -np.inf])))
    samples.append(("empty", np.array([], dtype=float)))
    # values on the edges of the bins, the last edge in the last bin
    samples.append(("edges/integers", np.arange(0.0, 21.0)))
    samples.append(("edges/tenths", np.round(np.arange(0.0, 1.05, 0.05), 2)))
    samples.append(("edges/linspace", np.linspace(-1.0, 1.0, 101)))
    # values just below, on and just above the inner edges of a range which is not dyadic
    for bins in EDGE_BINS:
        inner = np.linspace(0.1, 0.7, bins + 1)[1:-1]
        near = [np.nextafter(inner, -np.inf), inner, np.nextafter(inner, np.inf)]
        samples.append((f"edges/{bins}", np.concatenate([[0.7, 0.1], *near])))
    # a wide range and small differences
    samples.append(("wide", rng.uniform(-1e12, 1e12, 64)))
    samples.append(("narrow", 1.0 + rng.uniform(0.0, 1e-12, 64)))
    # zeros of both signs, a negative zero is a zero; past numpy's small arrays as well
    mixed = np.round(rng.normal(0.0, 0.3, 300))
    mixed[rng.random(300) < 0.5] *= -1.0
    samples.append(("zeros/mixed", mixed))
    samples.append(("zeros/small", np.array([-0.0, 0.0, -0.0, 1.0, -0.0, 0.0, -1.0])))
    samples.append(("zeros/all-negative", np.full(6, -0.0)))
    # ranges numpy cannot cut into the bins, widened by 0.5 on both sides: too few doubles (a
    # scalar of floating point noise, a denormal range) and a width which overflows
    samples.append(("too-many-bins/noise", np.array([1.0, 1.0 + 2.2e-16])))
    samples.append(("too-many-bins/denormal", np.array([0.0, 5e-324])))
    samples.append(("too-many-bins/denormals", np.array([0.0, 1e-322, 5e-323])))
    samples.append(("too-many-bins/overflow", np.array([-1e308, 1e308])))
    samples.append(
        ("too-many-bins/overflow-inside", np.array([-1e308, 0.0, 3.0, 1e308]))
    )
    return samples


def summary_cases(rng: np.random.Generator) -> list[dict[str, Any]]:
    """The cases of `boxStats` and `histogram`, see the module docstring."""
    cases = []
    for name, values in summary_samples(rng):
        cases.append(
            {
                "name": name,
                "values": encode(values),
                "box": {
                    repr(whis): encode(box_stats(values, whis)) for whis in WHISKERS
                },
                "histogram": {
                    repr(bins): encode(histogram(values, bins)) for bins in BINS
                },
            }
        )
    return cases


def main() -> None:
    """Writes `population.json` next to this script."""
    rng = np.random.default_rng(20261202)
    data = scopes(rng)
    cases: list[tuple[str, str, Any]] = []

    # the scalars of the toy in their order, each reading the earlier ones as computed
    toy = data["toy"]
    knobs = [knob.id for knob in RISK.knobs]
    optional = [knob.id for knob in RISK.knobs if knob.optional]
    draws = list(toy["draws"])
    for scalar in RISK.scalars:
        tree = scalar_tree(
            scalar.formula,
            knobs=knobs,
            optional=optional,
            draws=draws,
            scalars=list(toy["scalars"]),
            times=TIMES,
        )
        cases.append((f"toy/{scalar.id}", "toy", tree))
        toy["scalars"][scalar.id] = scalar_values(tree, scope_of(toy))
    classifier = scalar_tree(
        CLASSIFIER,
        knobs=knobs,
        optional=optional,
        draws=draws,
        scalars=list(toy["scalars"]),
        times=TIMES,
    )
    cases.append(("toy/classifier", "toy", classifier))

    change = data["change"]
    for formula in (
        "at(C, 5)",
        "at(C, 15) / loglinear_intercept(C, 2, 15)",
        "max(C)",
        "min(-C)",
        "max(D) - min(D)",
        "max(C * u) + a",
        "loglinear_slope(C, 0, 20) * known_c",
        "piecewise(at(C, 15), known_a && max(C) > 2, min(C))",
    ):
        tree = scalar_tree(
            formula,
            knobs=list(change["knobs"]),
            optional=list(change["known"]),
            draws=list(change["draws"]),
            scalars=list(change["scalars"]),
            times=change["times"].tolist(),
        )
        cases.append((f"change/{formula}", "change", tree))

    for name, values in data.items():
        cases.extend(
            (case, name, tree) for case, tree in random_cases(name, values, rng, 120)
        )
    data.update(flat_scopes())
    cases.extend(flat_cases())

    evaluate = []
    for case, scope, tree in cases:
        result = scalar_values(tree, scope_of(data[scope]))
        evaluate.append(
            {
                "name": case,
                "scope": scope,
                "tree": encode(tree),
                "result": encode(result),
            }
        )
    fixture = {
        "_comment": "written by make_population.py, see there",
        "scopes": {
            name: {
                "times": encode(values["times"]),
                "knobs": encode(values["knobs"]),
                "known": encode(values["known"]),
                "curves": {
                    key: encode_curve(rows) for key, rows in values["curves"].items()
                },
                "draws": encode(values["draws"]),
                "scalars": encode(values["scalars"]),
            }
            for name, values in data.items()
        },
        "evaluate": evaluate,
        "summary": summary_cases(np.random.default_rng(20261203)),
    }
    text = json.dumps(fixture, separators=(",", ":"), allow_nan=False)
    (HERE / "population.json").write_text(text + "\n")
    print(
        f"{len(evaluate)} evaluate cases, {len(fixture['summary'])} summary cases, "
        f"{len(text) / 1024:.0f} kB"
    )


if __name__ == "__main__":
    main()
