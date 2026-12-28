"""Tests of the designs of a scan (`sbmlsim_core.sampling.design`, `unit_cube`) and of the
references of their targets (`sbmlsim_core.scan.references`) against sbmlsim 0.56: the oracle
fixtures `testdata/sampling/{designs,references}.json`.

The deterministic designs give the records, labels and values of sbmlsim (the bits of `local`
and `fit_repeats`, 4 units in the last place of the values of a distribution, the bits of the
unit cubes); the designs which sbmlsim drew with numpy (`random`, `lhs`, `population` and the
draws of the designs of a fit) give the records and the errors of sbmlsim, their draws come from
the streams of sbmlsim-core. The references of the engine core agree with the ones roadrunner
gave within 1e-8 relative, and a relative design of them gives the values of sbmlsim."""

import json
import math
import struct
from pathlib import Path
from typing import Any

import numpy
import pytest
import sbmlsim_core
from sbmlsim_core import sampling, scan

FIXTURES = Path(__file__).resolve().parents[2] / "testdata" / "sampling"
MODELS = FIXTURES / "models"


def load(name: str) -> list[dict[str, Any]]:
    """The cases of a fixture file."""
    fixture = json.loads((FIXTURES / name).read_text(encoding="utf-8"))
    assert fixture["header"]["format"] == "sampling-fixtures/1"
    return fixture["cases"]


DESIGNS = load("designs.json")
REFERENCES = load("references.json")
#: the rank tolerance of `FisherInformation` of sbmlsim
RANK_TOLERANCE = 1e-10


def from_bits(text: str) -> float:
    return float(struct.unpack("<d", struct.pack("<Q", int(text[2:], 16)))[0])


def ulps(a: float, b: float) -> int:
    """The distance of two doubles in units in the last place, 0 of two NaN."""
    if math.isnan(a) and math.isnan(b):
        return 0

    def ordered(x: float) -> int:
        bits = struct.unpack("<q", struct.pack("<d", x))[0]
        return -(2**63) - bits if bits < 0 else bits

    return abs(ordered(a) - ordered(b))


def fisher_statistics(matrix: list[list[float]], n: int) -> tuple[float, int]:
    """`sigma2` (cost 1) and the rank of the Fisher information of the fixtures."""
    eigenvalues = numpy.linalg.eigvalsh(numpy.asarray(matrix, dtype=float))
    largest = float(eigenvalues.max())
    rank = int((eigenvalues > RANK_TOLERANCE * largest).sum()) if largest > 0 else 0
    dof = n - len(matrix)
    return (2.0 / dof if dof > 0 else math.nan), rank


def request(case: dict[str, Any]) -> dict[str, Any]:
    """The request `design/1` of a case, as sbmlsim builds it of the arguments of its function."""
    name, data = case["case"], case["input"]
    arguments = data.get("arguments", {})
    if name.startswith("local"):
        references = (
            {"a": 2.0} if name == "local_unknown_target" else data["references"]
        )
        return {
            "method": "local",
            "targets": data["targets"],
            "options": {"delta": data["delta"]},
            "references": references,
            "domains": data["domains"],
        }
    if name.startswith("population"):
        options = {"n": arguments["n"], "function": data["function"]}
        if "method" in arguments:
            options["method"] = arguments["method"]
        return {
            "method": "population",
            "distributions": data["covariates"],
            "options": options,
            "seed": arguments["seed"],
        }
    if name.startswith("fit_parameters"):
        sigma2, rank = fisher_statistics(data["matrix"], data["n_data"])
        options = {
            "n": arguments["n"],
            "opid": "op",
            "sid": "best",
            "alpha": 0.95,
            "pids": data["pids"],
            "scales": data["scales"],
            "values": data["values"],
            "units": data["units"],
            "defaults": data["targets"],
            "information": numpy.asarray(data["matrix"]),
            "sigma2": sigma2,
            "rank": rank,
            "n_data": data["n_data"],
            "scaled": True,
        }
        if "targets" in arguments:
            options["targets"] = arguments["targets"]
        return {
            "method": "fit_parameters",
            "options": options,
            "seed": arguments["seed"],
        }
    if name.startswith("profile_parameters"):
        return {
            "method": "profile_parameters",
            "options": {
                "n": arguments["n"],
                "opid": "op",
                "alpha": 0.95,
                "sid": "best",
                "profiles": [profile_entry(data)],
            },
            "seed": arguments["seed"],
        }
    if name.startswith("posterior_parameters"):
        return {
            "method": "posterior_parameters",
            "options": {
                "n": arguments["n"],
                "opid": "op",
                "sid": "best",
                "method": "laplace",
                "objective": "posterior",
                "pids": data["pids"],
                "scales": data["scales"],
                "values": data["values"],
                "units": data["units"],
                "defaults": data["targets"],
                "covariance": data["covariance"],
            },
            "seed": arguments["seed"],
        }
    if name.startswith("fit_repeats"):
        sets = [
            {"sid": s["sid"], "cost": s["cost"], "values": s["values"]}
            for s in data["sets"]
        ]
        options = {
            "size": arguments["size"],
            "sets": sets,
            "units": data["sets"][0]["units"] if data["sets"] else {},
            "defaults": data["targets_of_parameters"],
        }
        if "targets" in arguments:
            options["targets"] = arguments["targets"]
        return {"method": "fit_repeats", "options": options}
    if "method" in data:
        method, arguments = data["method"], dict(arguments)
    else:
        method = "sobol"
        arguments = {k: v for k, v in data.items() if k != "distributions"}
    built: dict[str, Any] = {
        "method": method,
        "distributions": data["distributions"],
        "options": {
            k: v for k, v in arguments.items() if k not in ("seed", "correlation")
        },
        "references": data.get("references", {}),
    }
    for key in ("seed", "correlation"):
        if key in arguments:
            built[key] = arguments[key]
    return built


def profile_entry(data: dict[str, Any]) -> dict[str, Any]:
    """The entry of the profile of a case of `profile_parameters`."""
    keys = (
        "pid",
        "values",
        "costs",
        "converged",
        "index_optimum",
        "ci_lower",
        "ci_upper",
    )
    return {
        **{key: data[key] for key in keys},
        "bounds": data["bounds"],
        "scale": data["scale"],
        "unit": None,
        "value": 1.0,
        "target": data["pid"],
    }


def expected_record(case: dict[str, Any]) -> dict[str, Any]:
    return {**case["output"]["dimension"]["design"], "generator": sampling.GENERATOR}


def assert_values(found: Any, expected: list[str], limit: int, what: str) -> None:
    found = numpy.asarray(found, dtype=float).ravel()
    assert len(found) == len(expected), what
    for k, (a, b) in enumerate(zip(found, expected, strict=True)):
        distance = ulps(float(a), from_bits(b))
        assert distance <= limit, (
            f"{what}[{k}]: {a!r} {from_bits(b)!r} ({distance} ulps)"
        )


def assert_error(case: dict[str, Any], call: Any) -> None:
    error = case["error"]
    kind = {"ValueError": ValueError, "TypeError": TypeError}[error["type"]]
    with pytest.raises(kind) as raised:
        call()
    assert type(raised.value) is kind
    assert str(raised.value) == error["message"]


DETERMINISTIC = [
    c
    for c in DESIGNS
    if c["case"].startswith(("local", "sobol", "fast", "morris", "fit_repeats"))
]
FIT = [
    c
    for c in DESIGNS
    if c["case"].startswith(
        ("fit_parameters", "profile_parameters", "posterior_parameters")
    )
]
CHANGED = [
    c
    for c in DESIGNS
    if c["case"].startswith(("random", "lhs", "population"))
    and c["case"]
    not in (
        "population_no_mapping",
        "population_covariate_as_target",
        "population_wrong_length",
    )
]


def test_the_cases_are_all_read() -> None:
    assert len(DETERMINISTIC) + len(FIT) + len(CHANGED) + 3 == len(DESIGNS)


@pytest.mark.parametrize("case", DETERMINISTIC, ids=[c["case"] for c in DETERMINISTIC])
def test_a_deterministic_design_gives_the_record_and_the_values_of_sbmlsim(
    case: dict[str, Any],
) -> None:
    if case["error"] is not None:
        assert_error(case, lambda: sampling.design(request(case)))
        return
    answer = sampling.design(request(case))
    assert answer["record"] == expected_record(case)
    labels = case["output"]["dimension"]["labels"]
    assert answer["labels"] == (
        None if all(isinstance(x, int) for x in labels) else labels
    )
    exact = case["case"].startswith(("local", "fit_repeats"))
    for target, expected in case["output"]["values"].items():
        value = answer["values"][target]
        assert_values(
            value["values"], expected, 0 if exact else 4, f"{case['case']}.{target}"
        )
        has_unit = isinstance(case["output"]["dimension"]["values"][target], dict)
        assert (value["unit"] is not None) == has_unit
    assert list(answer["values"]) == list(case["output"]["values"])
    if "unit_cube" in case["output"]:
        cube = sampling.unit_cube(answer["record"], len(answer["values"]))
        expected_cube = [bits for row in case["output"]["unit_cube"] for bits in row]
        assert_values(cube, expected_cube, 0, f"{case['case']}.unit_cube")


@pytest.mark.parametrize("case", FIT, ids=[c["case"] for c in FIT])
def test_a_design_of_a_fit_gives_the_record_of_sbmlsim(case: dict[str, Any]) -> None:
    if case["error"] is not None:
        assert_error(case, lambda: sampling.design(request(case)))
        return
    answer = sampling.design(request(case))
    assert answer["record"] == expected_record(case)
    assert list(answer["values"]) == list(case["output"]["units"])
    n = case["input"]["arguments"]["n"]
    for value in answer["values"].values():
        assert value["values"].shape == (n,)
        assert numpy.isfinite(value["values"]).all()
    if case["case"].startswith("profile"):
        x, density = sampling.profile_density(profile_entry(case["input"]))
        assert_values(x, case["output"]["x"], 4, "x")
        assert_values(density, case["output"]["density"], 4, "density")
        recorded = [
            numpy.array([from_bits(b) for b in case["output"][k]])
            for k in ("x", "density")
        ]
        draws = sampling.draw_profile(*recorded, case["input"]["u"])
        assert_values(draws, case["output"]["draws_at_u"], 0, "draws_at_u")


@pytest.mark.parametrize("case", CHANGED, ids=[c["case"] for c in CHANGED])
def test_a_design_of_a_changed_generator_gives_the_record_and_the_errors_of_sbmlsim(
    case: dict[str, Any],
) -> None:
    if case["error"] is not None:
        assert_error(case, lambda: sampling.design(request(case)))
        return
    answer = sampling.design(request(case))
    record, arguments = answer["record"], case["input"]["arguments"]
    assert record["generator"] == "sbmlsim-core"
    assert record["options"]["n"] == arguments["n"]
    assert record["options"]["seed"] == arguments["seed"]
    if case["case"].startswith("population"):
        assert record["options"]["covariates"] == list(case["input"]["covariates"])
        assert list(answer["coordinates"]) == list(case["input"]["covariates"])
        assert answer["values"] == {}
    else:
        assert record["options"]["correlation"] == arguments.get("correlation")
        cube = sampling.unit_cube(record, len(answer["values"]))
        assert cube.shape == (arguments["n"], len(answer["values"]))


def test_a_design_of_the_largest_seed_and_of_a_drawn_seed() -> None:
    uniform = {"type": "Uniform", "lower": 0.0, "upper": 1.0, "relative": None}
    base = {"method": "lhs", "distributions": {"a": uniform}, "options": {"n": 8}}
    largest = sampling.design({**base, "seed": 2**64 - 1})
    assert largest["record"]["options"]["seed"] == 2**64 - 1
    drawn = sampling.design(base)
    seed = drawn["record"]["options"]["seed"]
    assert isinstance(seed, int) and 0 <= seed < 2**64
    again = sampling.design({**base, "seed": seed})
    numpy.testing.assert_array_equal(
        again["values"]["a"]["values"], drawn["values"]["a"]["values"]
    )
    with pytest.raises(ValueError, match=r"sbmlsim 0\.56"):
        sampling.unit_cube(
            {k: v for k, v in drawn["record"].items() if k != "generator"}, 1
        )


def test_a_clamped_local_design_reports_its_warnings() -> None:
    case = next(c for c in DESIGNS if c["case"] == "local_reference_outside_the_domain")
    answer = sampling.design(request(case))
    assert len(answer["warnings"]) == 2
    assert answer["warnings"][0].startswith("The steps of 2 of the 2 targets")


@pytest.mark.parametrize(
    "case", REFERENCES[:12], ids=[c["case"] for c in REFERENCES[:12]]
)
def test_the_references_of_the_engine_core_agree_with_roadrunner(
    case: dict[str, Any],
) -> None:
    data = case["input"]
    compiled = sbmlsim_core.compile_sbml(
        (MODELS / data["model"]).read_text(encoding="utf-8")
    )
    model = sbmlsim_core.Runtime().load_compiled(compiled)
    references_request = {
        "contract": scan.REFERENCES_CONTRACT,
        "targets": data["targets"],
        "simulation": data["simulation"],
    }
    if case["error"] is not None:
        with pytest.raises(sbmlsim_core.ScanError) as raised:
            scan.references(references_request, model)
        assert str(raised.value) == case["error"]["message"]
        return
    found = scan.references(references_request, model)
    assert list(found) == list(case["output"]["references"])
    for target, bits in case["output"]["references"].items():
        expected = from_bits(bits)
        value = found[target]
        magnitude = value["value"] if isinstance(value, dict) else value
        assert abs(magnitude - expected) <= 1e-8 * abs(expected), target
        assert isinstance(value, dict) == (case["output"]["units"][target] is not None)


def test_the_references_convert_a_change_with_the_units_of_the_host() -> None:
    compiled = sbmlsim_core.compile_sbml(
        (MODELS / "pk.xml").read_text(encoding="utf-8")
    )
    model = sbmlsim_core.Runtime().load_compiled(compiled)
    found = scan.references(
        {
            "contract": scan.REFERENCES_CONTRACT,
            "targets": ["V"],
            "changes": {"V": {"value": 3.0, "unit": "pot"}},
            "units": {"pot": "2 * litre"},
        },
        model,
    )
    assert found["V"] == {"value": 6.0, "unit": "litre"}


def test_a_relative_design_of_the_references_of_the_engine_gives_the_values_of_sbmlsim() -> (
    None
):
    case = next(c for c in DESIGNS if c["case"] == "sobol")
    compiled = sbmlsim_core.compile_sbml(
        (MODELS / "pk.xml").read_text(encoding="utf-8")
    )
    model = sbmlsim_core.Runtime().load_compiled(compiled)
    relative = [
        t for t, d in case["input"]["distributions"].items() if sampling.is_relative(d)
    ]
    references = scan.references(
        {"contract": scan.REFERENCES_CONTRACT, "targets": relative}, model
    )
    built = {**request(case), "references": references}
    answer = sampling.design(built)
    for target, expected in case["output"]["values"].items():
        assert_values(answer["values"][target]["values"], expected, 4, target)
    # the unit of the model, which pint writes otherwise in the record of sbmlsim
    assert answer["values"]["ke"]["unit"] is not None


def test_reference_matrix_preserves_defaults_units_and_input_order() -> None:
    model = sbmlsim_core.Runtime().load_compiled(
        sbmlsim_core.compile_sbml((MODELS / "pk.xml").read_text(encoding="utf-8"))
    )
    request = {
        "contract": scan.REFERENCES_CONTRACT,
        "targets": ["V", "V"],
        "changes": {"V": {"value": 3.0, "unit": "pot"}},
        "units": {"pot": "2 * litre"},
    }
    default = {"type": "Simulation", "start": 0.0, "end": 1.0, "time_unit": "min"}
    changed = {**default, "preinit_changes": {"V": {"value": 7.0, "unit": "pot"}}}
    rows = scan.reference_matrix(request, [default, changed, default], model)
    numpy.testing.assert_array_equal(rows, [[6.0], [14.0], [6.0]])
    assert rows.flags.c_contiguous
    assert scan.reference_matrix(request, [], model).shape == (0, 1)
    invalid = {**default, "preinit_changes": {"no_such_target": 1.0}}
    with pytest.raises(sbmlsim_core.ScanError) as failed:
        scan.reference_matrix(request, [changed, invalid], model)
    assert failed.value.point == 1
