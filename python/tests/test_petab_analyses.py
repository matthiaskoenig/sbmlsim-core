"""The analyses of a PEtab problem at its best fit, the ones of `crates/petab/tests/analyses.rs`."""

import math
from pathlib import Path

import numpy as np
import pytest
from sbmlsim_core import fitplots, petab

ROOT = Path(__file__).resolve().parents[2]
BOEHM = ROOT / "apps" / "petab-dashboard" / "examples" / "Boehm_JProteomeRes2014"

MODEL = """<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="conversion">
    <listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
    <listOfSpecies>
      <species id="A" compartment="c" initialConcentration="1"
        hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      <species id="B" compartment="c" initialConcentration="0"
        hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="k1" value="0.8" constant="true"/>
      <parameter id="k2" value="0.6" constant="true"/>
      <parameter id="k3" value="1" constant="true"/>
    </listOfParameters>
    <listOfReactions>
      <reaction id="forward" reversible="false">
        <listOfReactants>
          <speciesReference species="A" stoichiometry="1" constant="true"/>
        </listOfReactants>
        <listOfProducts>
          <speciesReference species="B" stoichiometry="1" constant="true"/>
        </listOfProducts>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply><times/><ci>k1</ci><ci>A</ci></apply></math></kineticLaw>
      </reaction>
      <reaction id="backward" reversible="false">
        <listOfReactants>
          <speciesReference species="B" stoichiometry="1" constant="true"/>
        </listOfReactants>
        <listOfProducts>
          <speciesReference species="A" stoichiometry="1" constant="true"/>
        </listOfProducts>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply><times/><ci>k2</ci><ci>B</ci></apply></math></kineticLaw>
      </reaction>
    </listOfReactions>
  </model>
</sbml>"""

YAML = """format_version: 2.0.0
parameter_files: [parameters.tsv]
model_files:
  {model}: {{location: model.xml, language: sbml}}
observable_files: [observables.tsv]
measurement_files: [measurements.tsv]
"""

TIMES = [0.0, 0.5, 1.0, 2.0, 3.0, 5.0, 8.0, 12.0]


def a_of(k1: float, k2: float, t: float) -> float:
    """`A(t)` of the conversion from `A(0) = 1`."""
    return k2 / (k1 + k2) + k1 / (k1 + k2) * math.exp(-(k1 + k2) * t)


def conversion() -> petab.Problem:
    """The conversion of `k1 = 0.5`, `k2 = 0.3` with a parameter `k3` no reaction reads."""
    rows = []
    for k, t in enumerate(TIMES):
        a = a_of(0.5, 0.3, t)
        noise = 0.01 * (k % 3 - 1)
        rows.append(f"obs_a\t{t}\t{a + noise!r}\n")
        rows.append(f"obs_b\t{t}\t{1.0 - a - noise!r}\n")
    files = {
        "problem.yaml": YAML.format(model="conversion").encode(),
        "model.xml": MODEL.encode(),
        "observables.tsv": (
            b"observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\n"
            b"obs_a\tA\t0.02\tnormal\nobs_b\tB\t0.02\tnormal\n"
        ),
        "measurements.tsv": (
            "observableId\ttime\tmeasurement\n" + "".join(rows)
        ).encode(),
        "parameters.tsv": (
            b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate\n"
            b"k1\t0.01\t10\t0.8\ttrue\nk2\t0.01\t10\t0.6\ttrue\nk3\t0.01\t10\t1\ttrue\n"
        ),
    }
    return petab.Problem.from_files(files, "problem.yaml")


@pytest.fixture(scope="module")
def fitted() -> tuple[petab.Problem, list[float]]:
    problem = conversion()
    return problem, problem.fit({"max_iterations": 200}, threads=2)["x"]


def test_the_profile_of_an_identifiable_parameter_is_the_parabola_of_its_error(
    fitted: tuple[petab.Problem, list[float]],
) -> None:
    problem, x = fitted
    fisher = problem.fisher(x, threads=2)
    assert fisher["jacobian"] == "sensitivities"
    profiles = problem.profile(x, parameters=["k1", "k3"], threads=2)
    assert [p["parameter"] for p in profiles["profiles"]] == ["k1", "k3"]
    assert profiles["level"] == 0.95
    assert profiles["threshold"] - profiles["minimum"] == pytest.approx(
        3.841458820694124 / 2
    )

    k1 = profiles["profiles"][0]
    assert k1["identifiability"] == "identifiable"
    assert k1["scale"] == "log10"
    lower, upper = k1["interval"]
    assert lower < x[0] < upper
    se = fisher["standard_errors"][0]
    near = 0
    for value, objective in zip(k1["values"], k1["objectives"], strict=True):
        rise = objective - k1["objective"]
        if 0.05 < rise < 1.0:
            parabola = 0.5 * ((math.log10(value) - math.log10(x[0])) / se) ** 2
            assert rise == pytest.approx(parabola, rel=0.1)
            near += 1
    assert near >= 2

    k3 = profiles["profiles"][1]
    assert k3["identifiability"] == "structural"
    assert k3["interval"] == [None, None]
    assert max(abs(o - k3["objective"]) for o in k3["objectives"]) < 1e-6
    assert k3["values"][0] == pytest.approx(0.01)
    assert k3["values"][-1] == pytest.approx(10.0)


def test_the_fisher_information_of_the_sensitivities_is_the_one_of_the_differences(
    fitted: tuple[petab.Problem, list[float]],
) -> None:
    problem, x = fitted
    exact = problem.fisher(x, threads=2)
    differences = problem.fisher(x, jacobian="central_differences", threads=2)
    assert differences["jacobian"] == "central_differences"
    np.testing.assert_allclose(
        exact["information"], differences["information"], rtol=1e-4, atol=1e-4
    )
    assert exact["rank"] == 2
    assert math.isnan(exact["standard_errors"][2])
    assert all(math.isnan(v) for v in exact["intervals"][2])
    assert exact["correlation"][0][0] == pytest.approx(1.0)
    with pytest.raises(ValueError, match="jacobian"):
        problem.fisher(x, jacobian="forward")  # ty: ignore[invalid-argument-type]


def ishigami() -> petab.Problem:
    """The Ishigami function of `a`, `b` and `c3` as an observable measured once."""
    model = """<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="ishigami">
    <listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
    <listOfParameters>
      <parameter id="a" value="0" constant="true"/>
      <parameter id="b" value="0" constant="true"/>
      <parameter id="c3" value="0" constant="true"/>
    </listOfParameters>
  </model>
</sbml>"""
    pi = math.pi
    files = {
        "problem.yaml": YAML.format(model="ishigami").encode(),
        "model.xml": model.encode(),
        "observables.tsv": (
            b"observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\n"
            b"y\tsin(a) + 7 * sin(b)^2 + 0.1 * c3^4 * sin(a)\t1\tnormal\n"
        ),
        "measurements.tsv": b"observableId\ttime\tmeasurement\ny\t0\t3.5\n",
        "parameters.tsv": (
            "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\n"
            + "".join(f"{p}\t{-pi!r}\t{pi!r}\t0\ttrue\n" for p in ("a", "b", "c3"))
        ).encode(),
    }
    return petab.Problem.from_files(files, "problem.yaml")


def test_the_sobol_indices_of_the_ishigami_function_are_its_known_ones() -> None:
    answer = ishigami().sensitivity(samples=4096, observables=["y"], seed=7)
    assert answer["method"] == "sobol"
    assert answer["evaluations"] == 4096 * 5
    assert answer["failed"] == 0
    assert answer["scales"] == ["lin", "lin", "lin"]
    assert [o["name"] for o in answer["outputs"]] == ["objective", "y"]
    y = answer["outputs"][1]
    np.testing.assert_allclose(y["S1"], [0.3139, 0.4424, 0.0], atol=0.03)
    np.testing.assert_allclose(y["ST"], [0.5576, 0.4424, 0.2437], atol=0.03)
    assert answer["observables"][0]["measurements"] == [0]


def test_the_elementary_effects_of_a_linear_observable_are_its_slopes() -> None:
    model = MODEL.replace("conversion", "linear")
    files = {
        "problem.yaml": YAML.format(model="linear").encode(),
        "model.xml": model.encode(),
        "observables.tsv": (
            b"observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\n"
            b"y\tk1 + 2 * k2\t1\tnormal\n"
        ),
        "measurements.tsv": b"observableId\ttime\tmeasurement\ny\t0\t0\ny\t1\t0\n",
        "parameters.tsv": (
            b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate\n"
            b"k1\t-1\t1\t0\ttrue\nk2\t-1\t1\t0\ttrue\n"
        ),
    }
    problem = petab.Problem.from_files(files, "problem.yaml")
    answer = problem.sensitivity(
        method="morris", samples=10, objective=False, observables=["y"]
    )
    assert answer["method"] == "morris"
    assert answer["evaluations"] == 30
    y = answer["outputs"][0]
    assert y["mu_star"] == pytest.approx([2.0, 4.0], abs=1e-9)
    assert "S1" not in y
    with pytest.raises(ValueError, match="method"):
        problem.sensitivity(method="fast")  # ty: ignore[invalid-argument-type]


def test_a_prediction_is_every_observable_on_a_grid_of_times() -> None:
    curves = conversion().predict([0.5, 0.3, 1.0], points=50)
    assert [c["observable"] for c in curves] == ["obs_a", "obs_b"]
    a = curves[0]
    assert a["experiment"] is None
    assert 50 <= len(a["time"]) <= 50 + len(TIMES)
    assert set(TIMES) <= set(a["time"])
    np.testing.assert_allclose(
        a["values"], [a_of(0.5, 0.3, t) for t in a["time"]], atol=1e-5
    )


def test_the_analyses_are_the_inputs_of_the_plots_of_a_fit(
    fitted: tuple[petab.Problem, list[float]],
) -> None:
    problem, x = fitted
    profiles = problem.profile(x, threads=2)
    assert fitplots.profiles(profiles).svg().startswith("<svg")
    assert fitplots.correlation(problem.fisher(x)).svg().startswith("<svg")
    sensitivity = problem.sensitivity(samples=64, observables=["obs_a", "obs_b"])
    assert "obs_b" in fitplots.sensitivity(sensitivity).svg()
    evaluation = problem.evaluate(x)
    measurements = [
        {"observableId": o, "time": t, "measurement": 0.0}
        for t in TIMES
        for o in ("obs_a", "obs_b")
    ]
    chart = fitplots.observables(
        {
            "measurements": measurements,
            "simulated": evaluation["simulated"],
            "sigma": evaluation["sigma"],
            "curves": problem.predict(x),
        }
    )
    assert chart.svg().startswith("<svg")


def test_the_analyses_of_boehm_at_its_best_fit() -> None:
    problem = petab.Problem.from_yaml(BOEHM / "problem.yaml")
    fit = problem.fit()
    x = fit["x"]
    fisher = problem.fisher(x)
    assert fisher["jacobian"] == "sensitivities"
    profiles = problem.profile(x, parameters=problem.parameters[:2])
    assert profiles["minimum"] == pytest.approx(fit["objective"], rel=1e-3)
    assert len(profiles["profiles"]) == 2
    sobol = problem.sensitivity(samples=64, observables=["pSTAT5A_rel"])
    assert sobol["evaluations"] == 64 * 11
    assert len(problem.predict(x)) == 3
