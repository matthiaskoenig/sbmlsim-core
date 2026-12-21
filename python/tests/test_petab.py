"""The PEtab v2 problems of `sbmlsim_core.petab`."""

import itertools
import math
from pathlib import Path
from typing import Literal

import pytest
import sbmlsim_core
from sbmlsim_core import Runtime, SbmlsimCoreError, UnsupportedError, petab

MODEL = """<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="decay">
    <listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
    <listOfSpecies>
      <species id="A" compartment="c" initialConcentration="1"
        hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters><parameter id="k" value="0.5" constant="true"/></listOfParameters>
    <listOfReactions>
      <reaction id="decay" reversible="false">
        <listOfReactants>
          <speciesReference species="A" stoichiometry="1" constant="true"/>
        </listOfReactants>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply><times/><ci>k</ci><ci>A</ci></apply></math></kineticLaw>
      </reaction>
    </listOfReactions>
  </model>
</sbml>"""

YAML = """format_version: 2.0.0
parameter_files: [parameters.tsv]
model_files:
  decay: {location: model.xml, language: sbml}
observable_files: [observables.tsv]
measurement_files: [measurements.tsv]
"""

TIMES = [1.0, 2.0, 4.0]


def files(k: float = 0.3) -> dict[str, bytes]:
    """The problem of a decay of the rate `k` measured without noise."""
    measurements = "observableId\ttime\tmeasurement\n" + "".join(
        f"obs_a\t{t}\t{math.exp(-k * t)!r}\n" for t in TIMES
    )
    return {
        "problem.yaml": YAML.encode(),
        "model.xml": MODEL.encode(),
        "observables.tsv": b"observableId\tobservableFormula\tnoiseFormula\nobs_a\tA\t0.1\n",
        "measurements.tsv": measurements.encode(),
        "parameters.tsv": (
            b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate\n"
            b"k\t0.01\t10\t0.5\ttrue\n"
        ),
    }


OSCILLATOR = """<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="oscillator">
    <listOfParameters>
      <parameter id="x" value="1" constant="false"/>
      <parameter id="v" value="0" constant="false"/>
      <parameter id="w" value="1" constant="true"/>
    </listOfParameters>
    <listOfRules>
      <rateRule variable="x"><math xmlns="http://www.w3.org/1998/Math/MathML">
        <ci>v</ci></math></rateRule>
      <rateRule variable="v"><math xmlns="http://www.w3.org/1998/Math/MathML">
        <apply><times/><apply><minus/><ci>w</ci></apply><ci>w</ci><ci>x</ci></apply>
      </math></rateRule>
    </listOfRules>
  </model>
</sbml>"""


def oscillator_files() -> dict[str, bytes]:
    """A harmonic oscillator measured every 10 time units up to 20000: about 4 s to evaluate at
    the tolerances of `slow_problem`, far beyond the deadline of the tests, which stop it."""
    measurements = "observableId\ttime\tmeasurement\n" + "".join(
        f"obs_x\t{10.0 * k}\t0.5\n" for k in range(1, 2001)
    )
    return {
        "problem.yaml": YAML.replace("decay", "oscillator").encode(),
        "model.xml": OSCILLATOR.encode(),
        "observables.tsv": b"observableId\tobservableFormula\tnoiseFormula\nobs_x\tx\t0.1\n",
        "measurements.tsv": measurements.encode(),
        "parameters.tsv": (
            b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate\n"
            b"w\t0.1\t10\t1\ttrue\n"
        ),
    }


def slow_problem(runtime: Runtime | None) -> petab.Problem:
    """The problem of `oscillator_files` on a runtime, at tight tolerances."""
    return petab.Problem.from_files(
        oscillator_files(),
        "problem.yaml",
        relative_tolerance=1e-12,
        absolute_tolerance=1e-14,
        runtime=runtime,
    )


def test_edit_exchange_and_evaluate() -> None:
    """An edited PEtab table is immediately consumable by the native compiler."""
    source = files()
    config = petab.read_manifest(source["problem.yaml"].decode())
    tables = {
        name: petab.read_table(name, data.decode())
        for name, data in source.items()
        if name.endswith(".tsv")
    }
    tables["parameters.tsv"][0]["nominalValue"] = "0.3"
    manifest, written = petab.render(config, tables)
    updated = {
        "problem.yaml": manifest.encode(),
        "model.xml": source["model.xml"],
        **{name: text.encode() for name, text in written.items()},
    }
    problem = petab.Problem.from_files(
        updated, "problem.yaml", relative_tolerance=1e-10
    )
    assert problem.nominal == [0.3]
    assert problem.evaluate()["chi2"] == pytest.approx(0.0, abs=1e-10)


def test_a_problem_is_evaluated_at_its_nominal_values() -> None:
    problem = petab.Problem.from_files(
        files(), "problem.yaml", relative_tolerance=1e-10, absolute_tolerance=1e-12
    )
    assert problem.parameters == ["k"]
    assert problem.nominal == [0.5]
    assert problem.n_measurements == 3
    evaluation = problem.evaluate()
    simulated = [math.exp(-0.5 * t) for t in TIMES]
    assert evaluation["simulated"] == pytest.approx(simulated, rel=1e-7)
    measured = [math.exp(-0.3 * t) for t in TIMES]
    chi2 = sum(((m - y) / 0.1) ** 2 for m, y in zip(measured, simulated, strict=True))
    llh = -0.5 * chi2 - 3 * math.log(math.sqrt(2 * math.pi) * 0.1)
    assert evaluation["chi2"] == pytest.approx(chi2, rel=1e-6)
    assert evaluation["llh"] == pytest.approx(llh, rel=1e-6)
    log_likelihoods = [
        -0.5 * ((m - y) / 0.1) ** 2 - math.log(math.sqrt(2 * math.pi) * 0.1)
        for m, y in zip(measured, simulated, strict=True)
    ]
    assert evaluation["log_likelihoods"] == pytest.approx(log_likelihoods, abs=1e-6)
    assert evaluation["log_likelihoods"].sum() == pytest.approx(evaluation["llh"])
    assert problem.llh([0.5]) == evaluation["llh"]
    assert evaluation["simulation_table"].startswith("observableId\texperimentId")
    assert evaluation["failures"] == []


def test_the_sensitivities_of_the_simulated_values() -> None:
    problem = petab.Problem.from_files(
        files(), "problem.yaml", relative_tolerance=1e-12, absolute_tolerance=1e-14
    )
    assert "simulated_sensitivities" not in problem.evaluate(simulation_table=False)
    evaluation = problem.evaluate([0.4], simulation_table=False, sensitivities=True)
    assert evaluation["simulated"] == pytest.approx(
        [math.exp(-0.4 * t) for t in TIMES], rel=1e-9
    )
    sensitivities = evaluation["simulated_sensitivities"]
    assert sensitivities.shape == (3, 1)
    # dA/dk of A = exp(-k t)
    expected = [-t * math.exp(-0.4 * t) for t in TIMES]
    assert sensitivities[:, 0] == pytest.approx(expected, rel=1e-8)
    assert evaluation["fallbacks"] == 0
    assert "simulation_table" not in evaluation


def test_a_problem_is_read_from_its_directory(tmp_path: Path) -> None:
    for name, content in files().items():
        (tmp_path / name).write_bytes(content)
    problem = petab.Problem.from_yaml(tmp_path / "problem.yaml")
    assert problem.n_simulations == 1
    (request,) = problem.requests()
    assert request["contract"] == "simulation/1"
    assert ["k", 0.5] in [list(value) for value in request["preinit"]]


def test_a_fit_finds_the_rate_of_the_data() -> None:
    problem = petab.Problem.from_files(files(), "problem.yaml")
    answer = problem.fit({"max_iterations": 100}, threads=2)
    assert answer["x"] == pytest.approx([0.3], rel=1e-5)
    # the tolerances of scipy of the gradient, the step and the cost stop the fit at the noise
    # of the integrator
    assert answer["status"] in {
        "SolverConverged",
        "RelativeCostTolerance",
        "RelativeParamTolerance",
        "RelativeCostAndParamTolerance",
    }
    # the data is the simulation: the objective is the normalization of the densities
    assert answer["objective"] == pytest.approx(
        3 * math.log(math.sqrt(2 * math.pi) * 0.1), abs=1e-6
    )
    assert len(answer["trace"]) == answer["iterations"] + 1
    assert answer["trace"][-1] == answer["cost"]
    fit_problem = problem.fit_problem(threads=2)
    cost = fit_problem.cost(fit_problem.start) - problem.cost_offset
    assert cost == pytest.approx(-problem.llh(), rel=1e-9)


def test_the_starts_of_a_fit_problem_run_next_to_each_other() -> None:
    problem = petab.Problem.from_files(
        files(), "problem.yaml", relative_tolerance=1e-10, absolute_tolerance=1e-12
    )
    fit_problem = problem.fit_problem(threads=4, jacobian="sensitivities")
    assert fit_problem.scales == ["log10"]
    starts = [[math.log10(k)] for k in (0.02, 0.1, 1.0, 5.0)]
    runs = fit_problem.optimize(starts, {"max_iterations": 100})
    assert len(runs) == 4
    for start, run in zip(starts, runs, strict=True):
        assert "error" not in run
        assert 10 ** run["x"][0] == pytest.approx(0.3, rel=1e-5)
        assert run["start_cost"] == pytest.approx(fit_problem.cost(start), rel=1e-12)
        assert run["cost"] <= run["start_cost"]
        assert run["iterations"] > 0 and run["evaluations"] > 0 and run["jacobians"] > 0
        assert run["seconds"] > 0
        # the cost at the start and after every iteration, the last the cost of the run
        trace = run["trace"]
        assert len(trace) == run["iterations"] + 1
        assert trace[0] == pytest.approx(run["start_cost"], rel=1e-12)
        assert trace[-1] == run["cost"]
        assert all(b <= a for a, b in itertools.pairwise(trace))
    # a run of the same start on one thread is the same fit
    (alone,) = problem.fit_problem(threads=1, jacobian="sensitivities").optimize(
        starts[:1], {"max_iterations": 100}
    )
    assert alone["x"][0] == runs[0]["x"][0]
    # the residuals of many points in one batch are the ones of every point
    many = fit_problem.evaluate_many(starts)
    assert many["residuals"].shape == (4, fit_problem.n_residuals)
    assert many["failed"].tolist() == [False] * 4
    for start, residuals in zip(starts, many["residuals"], strict=True):
        assert residuals.tolist() == fit_problem.residuals(start).tolist()
    assert fit_problem.evaluate_many([])["residuals"].shape == (
        0,
        fit_problem.n_residuals,
    )
    with pytest.raises(ValueError, match="settings"):
        fit_problem.optimize(starts, {"unknown": 1})
    with pytest.raises(ValueError, match="1 parameters"):
        fit_problem.optimize([[0.0, 1.0]])


def test_every_optimizer_of_the_fit_methods_runs_a_fit_problem() -> None:
    problem = petab.Problem.from_files(
        files(), "problem.yaml", relative_tolerance=1e-10, absolute_tolerance=1e-12
    )
    fit_problem = problem.fit_problem(threads=2, jacobian="sensitivities")
    assert set(sbmlsim_core.FIT_METHODS) >= {"trust_region", "lbfgsb", "cma_es"}
    start = [math.log10(2.0)]
    for name, method in sbmlsim_core.FIT_METHODS.items():
        assert method["kind"] in {
            "least_squares",
            "gradient",
            "derivative_free",
            "global",
        }
        assert "max_iterations" in method["settings"]
        # the tolerances an optimizer reads, which end it at the noise of the data
        settings = {"algorithm": name, "max_iterations": 500} | {
            field: 1e-10 for field in method["settings"] if field.endswith("_tolerance")
        }
        (run,) = fit_problem.optimize([start], settings)
        assert "error" not in run, f"{name}: {run.get('error')}"
        assert 10 ** run["x"][0] == pytest.approx(0.3, rel=1e-3), name
        assert run["evaluations"] > 0, name
        assert (run["jacobians"] > 0) == (
            method["kind"] in {"least_squares", "gradient"}
            or (name == "differential_evolution")
        ), name
    # the options of an optimizer are its block
    (run,) = fit_problem.optimize(
        [start],
        {"algorithm": {"cma_es": {"seed": 3, "population": 8}}, "max_iterations": 50},
    )
    assert "error" not in run
    with pytest.raises(ValueError, match="unknown field `memry`"):
        fit_problem.optimize([start], {"algorithm": {"lbfgsb": {"memry": 3}}})
    (run,) = fit_problem.optimize(
        [start], {"algorithm": "bobyqa", "gradient_tolerance": 1e-6}
    )
    assert "would ignore" in run["error"]


@pytest.mark.parametrize("parameter_jacobian", [False, True])
def test_the_sensitivities_of_a_fit_problem_are_the_derivatives(
    parameter_jacobian: bool,
) -> None:
    problem = petab.Problem.from_files(
        files(),
        "problem.yaml",
        relative_tolerance=1e-10,
        absolute_tolerance=1e-12,
        parameter_jacobian=parameter_jacobian,
    )
    fit_problem = problem.fit_problem(threads=2, jacobian="sensitivities")
    assert fit_problem.jacobian_of == "sensitivities"
    # positive finite bounds: the rate is searched as its decadic logarithm
    assert fit_problem.scales == ["log10"]
    z = math.log10(0.5)
    evaluation = fit_problem.evaluate([z], jacobian=True)
    assert not evaluation["failed"]
    # every experiment integrates its sensitivities: none fell back to the differences
    assert evaluation["fallbacks"] == 0
    assert fit_problem.sensitivity_fallbacks == 0
    residuals = evaluation["residuals"]
    jacobian = evaluation["jacobian"]
    assert jacobian is not None
    assert jacobian.shape == (fit_problem.n_residuals, 1)
    assert residuals == pytest.approx(fit_problem.residuals([z]), rel=1e-6, abs=1e-9)
    # the residual (y - m) / sigma of exp(-k t), k = 10^z: d/dz = -t k ln(10) y / sigma
    expected = [-t * 0.5 * math.log(10.0) * math.exp(-0.5 * t) / 0.1 for t in TIMES]
    assert [abs(row[0]) for row in jacobian[: len(TIMES)]] == pytest.approx(
        [abs(value) for value in expected], rel=1e-6
    )
    # one batch: the residuals are read off the simulations of the sensitivities
    before = fit_problem.simulations
    fit_problem.evaluate([z], jacobian=True)
    assert fit_problem.simulations - before == problem.n_simulations


def test_the_central_differences_of_a_fit_problem_are_the_derivatives() -> None:
    problem = petab.Problem.from_files(
        files(), "problem.yaml", relative_tolerance=1e-10, absolute_tolerance=1e-12
    )
    z = math.log10(0.5)
    # the residual (y - m) / sigma of exp(-k t), k = 10^z: d/dz = -t k ln(10) y / sigma
    expected = [-t * 0.5 * math.log(10.0) * math.exp(-0.5 * t) / 0.1 for t in TIMES]

    def apart(
        jacobian_of: Literal["difference_quotient", "central_differences"],
    ) -> float:
        fit_problem = problem.fit_problem(threads=2, jacobian=jacobian_of)
        assert fit_problem.jacobian_of == jacobian_of
        jacobian = fit_problem.evaluate([z], jacobian=True)["jacobian"]
        assert jacobian is not None
        column = [float(v) for v in jacobian[: len(TIMES), 0]]
        return max(
            abs(derivative - value) / abs(value)
            for derivative, value in zip(column, expected, strict=True)
        )

    central = apart("central_differences")
    forward = apart("difference_quotient")
    assert central < 1e-5
    assert central < forward / 100.0
    # one batch of the point and two points of the one parameter per experiment
    fit_problem = problem.fit_problem(threads=2, jacobian="central_differences")
    before = fit_problem.simulations
    fit_problem.evaluate([z], jacobian=True)
    assert fit_problem.simulations - before == 3 * problem.n_simulations


def test_a_fit_problem_evaluates_without_a_jacobian() -> None:
    problem = petab.Problem.from_files(files(), "problem.yaml")
    fit_problem = problem.fit_problem(threads=2, jacobian="difference_quotient")
    assert fit_problem.jacobian_of == "difference_quotient"
    x = fit_problem.start
    evaluation = fit_problem.evaluate(x)
    assert evaluation["jacobian"] is None
    assert not evaluation["failed"]
    assert evaluation["fallbacks"] == 0
    assert list(evaluation["residuals"]) == list(fit_problem.residuals(x))
    with_jacobian = fit_problem.evaluate(x, jacobian=True)
    assert list(with_jacobian["residuals"]) == list(fit_problem.residuals(x))
    assert with_jacobian["jacobian"] == pytest.approx(fit_problem.jacobian(x))


def test_a_fit_problem_refuses_an_unknown_jacobian() -> None:
    problem = petab.Problem.from_files(files(), "problem.yaml")
    with pytest.raises(ValueError, match="jacobian"):
        problem.fit_problem(jacobian="analytic")  # ty: ignore[invalid-argument-type]


def test_a_required_extension_is_refused() -> None:
    content = files()
    content["problem.yaml"] += (
        b"extensions:\n  other: {version: 1.0.0, required: true}\n"
    )
    with pytest.raises(UnsupportedError, match="'other'"):
        petab.Problem.from_files(content, "problem.yaml")


def test_a_problem_whose_parts_do_not_fit_is_refused() -> None:
    content = files()
    content["observables.tsv"] = (
        b"observableId\tobservableFormula\tnoiseFormula\nobs_a\tA * unknown\t0.1\n"
    )
    with pytest.raises(ValueError, match="'unknown'"):
        petab.Problem.from_files(content, "problem.yaml")


def test_a_problem_of_a_prior_without_bounds_is_fitted() -> None:
    """A gamma prior of a rate which is not bounded above, on the scale of the extension."""
    content = files()
    content["parameters.tsv"] = (
        b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate"
        b"\tpriorDistribution\tpriorParameters\n"
        b"k\t0\tinf\t0.5\ttrue\tgamma\t2;0.2\n"
    )
    content["problem.yaml"] += (
        b"extensions:\n  sbmlsim:\n    version: 0.5.0\n    required: false\n"
        b"    parameters:\n      k: {scale: LOG10}\n"
    )
    problem = petab.Problem.from_files(content, "problem.yaml")
    assert problem.bounds == ([0.0], [math.inf])
    fit_problem = problem.fit_problem(threads=2)
    cost = fit_problem.cost(fit_problem.start) - problem.cost_offset
    assert cost == pytest.approx(-problem.evaluate()["unnorm_log_posterior"], rel=1e-9)
    answer = problem.fit({"max_iterations": 100}, threads=2)
    # the data of k = 0.3 pulls the rate from the mode of the prior, 0.2
    assert 0.2 < answer["x"][0] < 0.31
    posterior = problem.evaluate(answer["x"])["unnorm_log_posterior"]
    assert answer["objective"] == pytest.approx(-posterior, rel=1e-9)


def test_a_prior_whose_density_is_not_bounded_is_refused_in_a_fit() -> None:
    content = files()
    content["parameters.tsv"] = (
        b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate"
        b"\tpriorDistribution\tpriorParameters\n"
        b"k\t0\t10\t0.5\ttrue\tgamma\t0.5;1\n"
    )
    problem = petab.Problem.from_files(content, "problem.yaml")
    assert math.isfinite(problem.evaluate()["log_prior"])
    with pytest.raises(UnsupportedError, match="not bounded"):
        problem.fit()


def test_the_models_of_a_problem_run_on_the_runtime_it_is_given(tmp_path: Path) -> None:
    """The deadline of the given runtime interrupts a simulation of the problem (#229)."""
    # a deadline of 1 ms (two ticks of 10 ms of the clock of the runtime) interrupts the
    # simulation of seconds, which fails with the trap of the engine
    evaluation = slow_problem(Runtime(timeout_ms=1)).evaluate()
    ((experiment, message),) = evaluation["failures"]
    assert experiment == 0
    assert "interrupt" in message
    assert math.isnan(evaluation["llh"])
    # so does a problem read from its directory
    for name, content in oscillator_files().items():
        (tmp_path / name).write_bytes(content)
    from_directory = petab.Problem.from_yaml(
        tmp_path / "problem.yaml",
        relative_tolerance=1e-12,
        absolute_tolerance=1e-14,
        runtime=Runtime(timeout_ms=1),
    )
    assert "interrupt" in from_directory.evaluate()["failures"][0][1]
    # a runtime without a deadline evaluates a problem as the default runtime of the bindings
    unbounded = petab.Problem.from_files(
        files(), "problem.yaml", runtime=Runtime(timeout_ms=0)
    )
    evaluation = unbounded.evaluate()
    assert evaluation["failures"] == []
    assert evaluation["llh"] == petab.Problem.from_files(files(), "problem.yaml").llh()


def test_evaluations_share_only_immutable_measurement_metadata() -> None:
    content = files()
    content["problem.yaml"] = YAML.replace(
        "  decay: {location: model.xml, language: sbml}",
        "  slow: {location: model.xml, language: sbml}\n"
        "  fast: {location: model.xml, language: sbml}",
    ).encode()
    content["measurements.tsv"] = (
        b"modelId\tobservableId\ttime\tmeasurement\n"
        b"fast\tobs_a\t1\t1\nslow\tobs_a\t2\t1\nfast\tobs_a\t4\t1\n"
    )
    problem = petab.Problem.from_files(content, "problem.yaml")
    metadata = problem.simulation_metadata
    assert metadata == {
        "modelId": ("fast", "slow", "fast"),
        "observableId": ("obs_a",) * 3,
        "experimentId": ("",) * 3,
        "time": tuple(TIMES),
    }
    assert problem.simulation_metadata["time"] is metadata["time"]
    metadata.clear()
    assert problem.simulation_metadata["time"] == tuple(TIMES)
    default = problem.evaluate()
    first = problem.evaluate(simulation_table=False)
    assert first.keys() == default.keys() - {"simulation_table"}
    assert first["simulated"] == pytest.approx(default["simulated"])
    second = problem.evaluate([1.0], simulation_table=False)
    assert second["simulated"][0] != first["simulated"][0]
    assert first["simulated"] == pytest.approx(default["simulated"])


def drawing_files() -> dict[str, bytes]:
    """The problem of the decay whose rate is `k` times `d`, a draw of `uniform(0.5, 1.5)`."""
    draw = (
        '<listOfInitialAssignments><initialAssignment symbol="d">'
        '<math xmlns="http://www.w3.org/1998/Math/MathML"><apply>'
        '<csymbol encoding="text" definitionURL='
        '"http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol>'
        "<cn>0.5</cn><cn>1.5</cn></apply></math></initialAssignment>"
        "</listOfInitialAssignments><listOfReactions>"
    )
    model = (
        MODEL.replace(
            '<parameter id="k" value="0.5" constant="true"/>',
            '<parameter id="k" value="0.5" constant="true"/>'
            '<parameter id="d" value="1" constant="true"/>',
        )
        .replace("<listOfReactions>", draw)
        .replace("<ci>k</ci><ci>A</ci>", "<ci>k</ci><ci>d</ci><ci>A</ci>")
    )
    return {**files(), "model.xml": model.encode()}


def test_the_sensitivities_and_the_starts_of_a_problem_draw_from_its_seed() -> None:
    def problem(seed: int | None) -> petab.Problem:
        return petab.Problem.from_files(
            drawing_files(),
            "problem.yaml",
            relative_tolerance=1e-10,
            absolute_tolerance=1e-12,
            seed=seed,
        )

    seeded = problem(7)
    evaluation = seeded.evaluate([0.4], simulation_table=False, sensitivities=True)
    assert evaluation["failures"] == []
    sensitivities = evaluation["simulated_sensitivities"]
    again = seeded.evaluate([0.4], simulation_table=False, sensitivities=True)
    assert again["simulated_sensitivities"].tolist() == sensitivities.tolist()
    other = problem(8).evaluate([0.4], simulation_table=False, sensitivities=True)
    assert other["simulated_sensitivities"].tolist() != sensitivities.tolist()
    # the derivative in k of A = exp(-k d t) is -d t A, d the draw of the seed
    draws = [
        -s / (t * a)
        for s, t, a in zip(
            sensitivities[:, 0], TIMES, evaluation["simulated"], strict=True
        )
    ]
    assert draws == pytest.approx([draws[0]] * len(TIMES), rel=1e-6)
    assert 0.5 < draws[0] < 1.5

    fit_problem = seeded.fit_problem(threads=2, jacobian="sensitivities")
    starts = [[math.log10(k)] for k in (0.1, 1.0)]
    runs = fit_problem.optimize(starts, {"max_iterations": 100})
    for start, run in zip(starts, runs, strict=True):
        assert "error" not in run
        assert run["start_cost"] == pytest.approx(fit_problem.cost(start), rel=1e-12)
    many = fit_problem.evaluate_many(starts)
    assert many["failed"].tolist() == [False, False]
    for start, residuals in zip(starts, many["residuals"], strict=True):
        assert residuals.tolist() == fit_problem.residuals(start).tolist()

    # without a seed the draws refuse every simulation and its sensitivities
    unseeded = problem(None)
    evaluation = unseeded.evaluate([0.4], simulation_table=False, sensitivities=True)
    assert len(evaluation["failures"]) == 1
    assert "d__0" in str(evaluation["failures"])
    assert all(math.isnan(s) for s in evaluation["simulated_sensitivities"][:, 0])
    # a simulation which fails without its sensitivities as well has none to fall back to
    assert evaluation["fallbacks"] == 0
    # the problem of a fit, whose batches and starts are its conditions, before them
    with pytest.raises(SbmlsimCoreError, match=r"d__0.*seed"):
        unseeded.fit_problem(threads=2)


HIERARCHICAL = (
    Path(__file__).parents[2] / "crates" / "petab" / "tests" / "data" / "hierarchical"
)


def test_a_hierarchical_fit_reaches_the_optimum_of_the_full_fit() -> None:
    problem = petab.Problem.from_yaml(HIERARCHICAL / "problem.yaml")
    settings = {"max_iterations": 500}
    full = problem.fit(settings, threads=2)
    hierarchical = problem.fit(settings, threads=2, hierarchical=True)
    assert full["inner_parameters"] == []
    assert hierarchical["inner_parameters"] == [
        "scale_a",
        "offset_a",
        "sigma_a",
        "scale_b",
        "offset_c",
        "sigma_d",
    ]
    # the answer is every estimated parameter, the inner ones at their optimum
    assert len(hierarchical["x"]) == len(problem.parameters) == 9
    assert hierarchical["objective"] == pytest.approx(full["objective"], rel=1e-6)
    # the fit of every parameter takes forward differences, which end it within their noise
    # of the optimum: `sigma_a` is 1e-3 apart where the subspace of its Gauss-Newton model
    # stops (the objective 2e-7 relative), 8e-4 where the exact subproblem stops
    assert hierarchical["x"] == pytest.approx(full["x"], rel=2e-3)
    assert hierarchical["objective"] == pytest.approx(
        -problem.llh(hierarchical["x"]), rel=1e-9
    )
    # the problem of the hierarchical fit searches the outer parameters alone
    fit_problem = problem.fit_problem(
        threads=2, jacobian="sensitivities", hierarchical=True
    )
    assert fit_problem.parameters == ["k1", "k2", "sd_c"]


def test_the_problem_of_a_hierarchical_fit_gives_its_inner_parameters() -> None:
    problem = petab.Problem.from_yaml(HIERARCHICAL / "problem.yaml")
    answer = problem.fit({"max_iterations": 500}, threads=2, hierarchical=True)
    fit_problem = problem.fit_problem(
        threads=2, jacobian="sensitivities", hierarchical=True
    )
    assert fit_problem.inner_parameters == answer["inner_parameters"]
    full = dict(zip(problem.parameters, answer["x"], strict=True))
    outer = [full[parameter] for parameter in fit_problem.parameters]
    # the point of the search space of the outer optimum, on the scales of the fit
    x = [
        math.log10(value) if scale == "log10" else value
        for value, scale in zip(outer, fit_problem.scales, strict=True)
    ]
    out = fit_problem.evaluate(x, jacobian=True)
    simulations = fit_problem.simulations
    inner = fit_problem.inner_values(x)
    # remembered from the evaluation of the point, without another simulation
    assert fit_problem.simulations == simulations
    assert inner == pytest.approx(
        [full[parameter] for parameter in answer["inner_parameters"]], rel=1e-6
    )
    # the profiled residuals are the ones of every parameter with the inner optimum
    assert 0.5 * float(out["residuals"] @ out["residuals"]) - problem.cost_offset == (
        pytest.approx(-problem.llh(answer["x"]), rel=1e-9)
    )
    # a point the problem does not remember runs one batch
    moved = [value * 1.01 for value in x]
    assert len(fit_problem.inner_values(moved)) == len(inner)
    assert fit_problem.simulations > simulations
    # the problem of a fit of every parameter has none
    every = problem.fit_problem(threads=2, jacobian="sensitivities")
    assert every.inner_parameters == []
    with pytest.raises(ValueError, match="no inner problem"):
        every.inner_values(every.start)


def test_a_hierarchical_fit_takes_either_model_of_its_trust_region() -> None:
    problem = petab.Problem.from_yaml(HIERARCHICAL / "problem.yaml")
    # a BFGS model by default, the Gauss-Newton one of a fit of every parameter on request
    bfgs = problem.fit({"max_iterations": 500}, threads=2, hierarchical=True)
    gauss_newton = problem.fit(
        {"max_iterations": 500, "hessian": "gauss_newton"}, threads=2, hierarchical=True
    )
    explicit = problem.fit(
        {"max_iterations": 500, "hessian": "bfgs"}, threads=2, hierarchical=True
    )
    assert explicit["x"] == bfgs["x"]
    assert explicit["iterations"] == bfgs["iterations"]
    assert gauss_newton["objective"] == pytest.approx(bfgs["objective"], rel=1e-6)
    assert gauss_newton["x"] == pytest.approx(bfgs["x"], rel=1e-3)
    with pytest.raises(ValueError, match="hessian"):
        problem.fit({"hessian": "newton"}, threads=2, hierarchical=True)
    # an optimizer of the cost alone has no model of the trust region
    with pytest.raises(SbmlsimCoreError, match=r"hessian.*lbfgsb would ignore"):
        problem.fit({"algorithm": "lbfgsb", "hessian": "bfgs"}, threads=2)


def test_a_fit_takes_either_subproblem_of_its_trust_region() -> None:
    problem = petab.Problem.from_yaml(HIERARCHICAL / "problem.yaml")
    for hierarchical in (False, True):
        fits = {
            subproblem: problem.fit(
                {"max_iterations": 500, "subproblem": subproblem},
                threads=2,
                hierarchical=hierarchical,
            )
            for subproblem in ("exact", "two_dimensional")
        }
        assert fits["two_dimensional"]["objective"] == pytest.approx(
            fits["exact"]["objective"], rel=1e-6
        )
        assert fits["two_dimensional"]["x"] == pytest.approx(
            fits["exact"]["x"], rel=1e-3
        )
    with pytest.raises(ValueError, match="subproblem"):
        problem.fit({"subproblem": "cg"}, threads=2)
    # an optimizer of the cost alone has no trust region
    with pytest.raises(SbmlsimCoreError, match=r"subproblem.*lbfgsb would ignore"):
        problem.fit({"algorithm": "lbfgsb", "subproblem": "exact"}, threads=2)


def test_a_hierarchical_fit_of_a_problem_without_inner_parameters_is_refused() -> None:
    problem = petab.Problem.from_files(files(), "problem.yaml")
    with pytest.raises(UnsupportedError, match="marks no estimated parameter"):
        problem.fit(hierarchical=True)


def _hybrid_decay() -> dict[str, bytes]:
    """A' = -(weight * A + bias) * A, with a frozen bias."""
    from io import BytesIO

    h5py = pytest.importorskip("h5py")
    data = files()
    data["problem.yaml"] += b"""mapping_files: [mapping.tsv]
extensions:
  sciml:
    version: 0.1.0
    required: true
    array_files: [arrays.hdf5]
    hybridization_files: [hybrid.tsv]
    neural_networks:
      net: {location: net.yaml, pre_initialization: false, format: YAML}
"""
    data["net.yaml"] = b"""nn_model_id: net
inputs: [{input_id: x}]
layers:
  - {layer_id: fc, layer_type: Linear, args: {in_features: 1, out_features: 1, bias: true}}
forward:
  - {name: x, op: placeholder, target: x, args: []}
  - {name: y, op: call_module, target: fc, args: [x]}
  - {name: output, op: output, target: output, args: [y]}
"""
    data["parameters.tsv"] = (
        b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate\n"
        b"all\t0.01\t1\tarray\ttrue\nbias\t-inf\tinf\tarray\tfalse\n"
    )
    data["mapping.tsv"] = (
        b"petabEntityId\tmodelEntityId\nx\tnet.inputs[0][0]\ny\tnet.outputs[0][0]\n"
        b"all\tnet.parameters\nbias\tnet.parameters[fc].bias\n"
    )
    data["hybrid.tsv"] = b"targetId\ttargetValue\nx\tA\nk\ty\n"
    buf = BytesIO()
    with h5py.File(buf, "w") as f:
        f["metadata/pytorch_format"] = True
        f["parameters/net/fc/weight"] = [[0.4]]
        f["parameters/net/fc/bias"] = [0.1]
    data["arrays.hdf5"] = buf.getvalue()
    return data


def test_sciml_fit_and_reload():
    """The fitted network preserves the frozen bias and every trajectory."""
    data = _hybrid_decay()
    p = petab.Problem.from_files(data, "problem.yaml", parameter_jacobian=True)
    assert p.parameters == ["net__fc__weight__0_0"]
    assert p.networks[0]["pattern"] == "rhs"
    assert p.networks[0]["estimated"] == 1
    assert p.networks[0]["parameters"] == 2
    ev = p.evaluate(sensitivities=True)
    for t, y, (dy,) in zip(
        TIMES, ev["simulated"], ev["simulated_sensitivities"], strict=True
    ):
        exp = math.exp(0.1 * t)
        expected = 0.1 / (0.5 * exp - 0.4)
        assert y == pytest.approx(expected, rel=2e-6)
        assert dy == pytest.approx(-10 * (exp - 1) * expected**2, rel=2e-5)
    fit = p.fit({"max_iterations": 8})
    assert p.llh(fit["x"]) > p.llh()
    data["arrays.hdf5"] = p.network_arrays(fit["x"])
    restored = petab.Problem.from_files(data, "problem.yaml")
    assert restored.nominal == list(fit["x"])
    assert restored.llh() == pytest.approx(p.llh(fit["x"]), abs=1e-10)


def test_sciml_invalid_files():
    """Reject truncated weights and two conflicting writes to the model."""
    data = _hybrid_decay()
    with pytest.raises(ValueError, match=r"arrays\.hdf5"):
        petab.Problem.from_files({**data, "arrays.hdf5": b"broken"}, "problem.yaml")
    data["parameters.tsv"] += b"k\t0\t1\t0.5\ttrue\n"
    with pytest.raises(ValueError, match="conflicting writers"):
        petab.Problem.from_files(data, "problem.yaml")


def test_sciml_missing_input_array() -> None:
    """An unmatched condition must not silently give the network zero."""
    from io import BytesIO

    h5py = pytest.importorskip("h5py")
    data = _hybrid_decay()
    data["mapping.tsv"] = data["mapping.tsv"].replace(b"inputs[0][0]", b"inputs[0]")
    data["hybrid.tsv"] = data["hybrid.tsv"].replace(b"x\tA", b"x\tarray")
    buf = BytesIO(data["arrays.hdf5"])
    with h5py.File(buf, "r+") as f:
        f["inputs/x/other"] = [2.0]
    data["arrays.hdf5"] = buf.getvalue()
    with pytest.raises(ValueError, match="missing array 'x'"):
        petab.Problem.from_files(data, "problem.yaml")


def test_sciml_reject_weight_collision() -> None:
    """A network parameter must not overwrite an existing model parameter."""
    data = _hybrid_decay()
    data["model.xml"] = data["model.xml"].replace(
        b"</listOfParameters>",
        b'<parameter id="net__fc__weight__0_0" value="3" constant="true"/></listOfParameters>',
    )
    with pytest.raises(ValueError, match="duplicate weight symbol"):
        petab.Problem.from_files(data, "problem.yaml")


def _indexed_decay():
    data = _hybrid_decay()
    data["mapping.tsv"] += (
        b"special\tnet.parameters[fc].weight[0, 0]\n"
        b"frozen\tnet.parameters[fc].bias[0]\n"
    )
    data["parameters.tsv"] = (
        b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate"
        b"\tpriorDistribution\tpriorParameters\tparameterScale\n"
        b"all\t0.01\t1\t0.22\ttrue\tuniform\t0;1\tlin\n"
        b"special\t0.1\t0.9\tarray\ttrue\tnormal\t0.3;0.2\tlog10\n"
        b"frozen\t0\t1\t0.15\tfalse\tnormal\t0;0.01\tlin\n"
    )
    return data


def test_sciml_element_settings():
    """The most specific row wins for all columns, even over numeric defaults."""
    data = _indexed_decay()
    p = petab.Problem.from_files(data, "problem.yaml")
    assert p.nominal == [0.4]
    assert p.parameters == ["net__fc__weight__0_0"]
    assert p.bounds == ([0.1], [0.9])
    ev = p.evaluate()
    mass = (math.erf(3 / math.sqrt(2)) + math.erf(1 / math.sqrt(2))) / 2
    assert ev["log_prior"] == pytest.approx(
        -0.5 * (0.5**2 + math.log(2 * math.pi * 0.2**2)) - math.log(mass)
    )
    fit = p.fit_problem(jacobian="sensitivities")
    assert fit.scales == ["log10"]
    assert fit.cost(fit.start) - p.cost_offset == pytest.approx(
        -ev["unnorm_log_posterior"]
    )
    data["arrays.hdf5"] = p.network_arrays([0.6])
    data["problem.yaml"] += (
        b"  sbmlsim:\n    version: 0.5.0\n    required: false\n"
        b"    parameters:\n      special: {scale: LOG}\n"
    )
    restored = petab.Problem.from_files(data, "problem.yaml")
    assert restored.nominal == [0.6]
    assert restored.fit_problem().scales == ["log"]
    assert restored.llh() == pytest.approx(p.llh([0.6]))
    # Fully indexed tables need no default row.
    data["parameters.tsv"] = b"\n".join(
        line
        for line in data["parameters.tsv"].split(b"\n")
        if not line.startswith(b"all\t")
    )
    assert petab.Problem.from_files(data, "problem.yaml").nominal == [0.6]


@pytest.mark.parametrize("index", ["-1,0", "1,0", "0", "0,0,0", "0,", "a,0"])
def test_sciml_invalid_element(index):
    data = _indexed_decay()
    data["mapping.tsv"] = data["mapping.tsv"].replace(b"0, 0", index.encode())
    with pytest.raises(ValueError, match="invalid element"):
        petab.Problem.from_files(data, "problem.yaml")


def test_sciml_duplicate_element():
    data = _indexed_decay()
    data["mapping.tsv"] += b"other\tnet.parameters[fc].weight[0,0]\n"
    data["parameters.tsv"] += b"other\t0\t1\tarray\ttrue\t\t\tlin\n"
    with pytest.raises(ValueError, match="duplicate element"):
        petab.Problem.from_files(data, "problem.yaml")
