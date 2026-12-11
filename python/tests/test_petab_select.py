"""The selection of a model of a PEtab problem, the one of `crates/petab/tests/select.rs`.

The problem is the one of the test cases of petab-select in PEtab v2 (`testdata/petab_select`),
whose expected selected models and criteria the tests compare with.
"""

import json
from pathlib import Path

import pytest
from sbmlsim_core import petab, results

ROOT = Path(__file__).resolve().parents[2]
SELECT = ROOT / "testdata" / "petab_select"


@pytest.fixture(scope="module")
def problem() -> petab.Problem:
    return petab.Problem.from_yaml(str(SELECT / "problem.yaml"))


def test_forward_selection_recovers_the_model_of_petab_select(
    problem: petab.Problem,
) -> None:
    answer = problem.select(SELECT / "model_space.tsv", starts=4, seed=3)
    assert answer["contract"] == "select/1"
    assert answer["selected"] == "M1_3-000"
    assert answer["stop"] == "no_improvement"
    best = next(c for c in answer["candidates"] if c["id"] == answer["selected"])
    assert best["estimated"] == ["k1", "sigma_x2"]
    assert best["parameters"] == {"k1": "estimate", "k2": 0.1, "k3": 0.0}
    assert best["objective"] == pytest.approx(-4.352662995581719, rel=1e-6)
    assert best["criteria"]["AIC"] == pytest.approx(-4.705325991163438, rel=1e-6)
    assert [step["candidates"] for step in answer["steps"]] == [
        ["M1_0-000"],
        ["M1_1-000", "M1_2-000", "M1_3-000"],
        ["M1_5-000", "M1_6-000"],
    ]
    assert len(best["runs"]) == 4
    ranking = answer["ranking"]
    assert ranking[0]["id"] == "M1_3-000"
    assert sum(row["weight"] for row in ranking) == pytest.approx(1.0)


def test_a_space_is_a_table_its_text_or_a_list_of_subspaces(
    problem: petab.Problem,
) -> None:
    text = (SELECT / "model_space_subspace.tsv").read_text()
    from_text = problem.select(text, method="brute_force", criterion="BIC", starts=2)
    subspaces = [
        {
            "id": "M1",
            "parameters": {
                "k1": [0, 0.2, "estimate"],
                "k2": [0, 0.1, "estimate"],
                "k3": [0, "estimate"],
            },
        }
    ]
    from_list = problem.select(
        subspaces, method="brute_force", criterion="BIC", starts=2
    )
    path = str(SELECT / "model_space_subspace.tsv")
    from_path = problem.select(path, method="brute_force", criterion="BIC", starts=2)
    assert from_text["selected"] == from_list["selected"] == "M1-110"
    assert len(from_text["candidates"]) == 18
    assert from_text["candidates"] == from_list["candidates"] == from_path["candidates"]
    best = next(c for c in from_text["candidates"] if c["id"] == "M1-110")
    assert best["criteria"]["BIC"] == pytest.approx(-6.383646034817486, rel=1e-6)


def test_a_selection_is_the_same_on_any_number_of_threads(
    problem: petab.Problem,
) -> None:
    space = SELECT / "model_space.tsv"
    one = problem.select(
        space, method="backward", criterion="AICc", starts=3, threads=1
    )
    four = problem.select(
        space, method="backward", criterion="AICc", starts=3, threads=4
    )
    del one["seconds"], four["seconds"]
    assert json.dumps(one) == json.dumps(four)
    assert one["selected"] == "M1_3-000"


def test_a_candidate_which_estimates_nothing_is_evaluated() -> None:
    problem = petab.Problem.from_yaml(str(SELECT / "problem_unit_noise.yaml"))
    answer = problem.select(SELECT / "model_space_unit_noise.tsv", starts=2)
    best = next(c for c in answer["candidates"] if c["id"] == answer["selected"])
    assert best["id"] == "M1_0-000"
    assert best["n_estimated"] == 0
    assert best["runs"] == []
    assert best["objective"] == pytest.approx(5.558597930767597, rel=1e-9)


def test_a_selection_refuses_what_it_does_not_know(problem: petab.Problem) -> None:
    space = SELECT / "model_space.tsv"
    with pytest.raises(ValueError, match="no method"):
        problem.select(space, method="bidirectional")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="no criterion"):
        problem.select(space, criterion="DIC")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="max_models"):
        problem.select(space, method="brute_force", max_models=4)
    with pytest.raises(ValueError, match="swap_parameter_sets"):
        problem.select(space, method="famos")
    with pytest.raises(ValueError, match="famos"):
        problem.select(space, famos={"n_reattempts": 1})
    with pytest.raises(ValueError, match="famos"):
        problem.select(space, method="famos", famos={"swap_sets": []})
    with pytest.raises(ValueError, match="no model of the space"):
        problem.select(space, start="M9-000")
    with pytest.raises(ValueError, match="k9"):
        problem.select("model_subspace_id\tk9\nM\t0;estimate\n")
    with pytest.raises(ValueError, match="space"):
        problem.select([{"id": "M", "parameters": {"k1": "maybe"}}])
    with pytest.raises(OSError, match="cannot read"):
        problem.select(SELECT / "missing.tsv")
    with pytest.raises(OSError, match="cannot read"):
        problem.select("missing.tsv")
    with pytest.raises(ValueError, match="sampling"):
        problem.select(space, sampling="sobol")  # ty: ignore[invalid-argument-type]


def test_a_selection_reads_back_from_a_store_of_results(problem: petab.Problem) -> None:
    answer = problem.select(
        SELECT / "model_space.tsv", method="backward", criterion="AICc", starts=3
    )
    store = results.Results(problem)
    store.add("select", answer)
    again = results.loads(store.dumps(), problem=problem).get("select")
    # every value of the answer, its doubles to the bit, as select gave it
    assert json.dumps(again, sort_keys=True) == json.dumps(answer, sort_keys=True)
    assert again["fit"]["sampling"] == "uniform"


def test_famos_switches_its_method_from_a_start_model_of_petab_select(
    problem: petab.Problem, tmp_path: Path
) -> None:
    famos = {"swap_parameter_sets": [["k1", "k2", "k3"]], "consecutive_laterals": True}
    answer = problem.select(
        SELECT / "model_space_subspace.tsv",
        method="famos",
        start="M1-221",
        famos=famos,
        starts=3,
    )
    methods = [step["method"] for step in answer["steps"]]
    assert methods[:3] == ["forward", "backward", "backward"]
    best = next(c for c in answer["candidates"] if c["id"] == answer["selected"])
    assert best["criteria"]["AIC"] == min(
        c["criteria"]["AIC"] for c in answer["candidates"]
    )
    # a start model of petab-select, as a dict and as its YAML file
    model = {
        "model_subspace_id": "M1_0",
        "parameters": {"k1": 0, "k2": 0, "k3": 0},
        "criteria": {"NLLH": "inf"},
    }
    path = tmp_path / "predecessor_model.yaml"
    path.write_text(
        "model_subspace_id: M1_0\nparameters: {k1: 0, k2: 0, k3: 0}\ncriteria: {NLLH: inf}\n"
    )
    space = SELECT / "model_space.tsv"
    of_dict = problem.select(space, start=model, starts=2)
    of_yaml = problem.select(space, start=path, starts=2)
    del of_dict["seconds"], of_yaml["seconds"]
    assert of_dict == of_yaml
    assert of_dict["steps"][0]["predecessor"] == "M1_0-000"
    assert of_dict["steps"][0]["candidates"] == ["M1_1-000", "M1_2-000", "M1_3-000"]
    assert of_dict["selected"] == "M1_3-000"


def test_the_subspaces_of_a_space_select_in_their_problems(
    problem: petab.Problem,
) -> None:
    other = petab.Problem.from_yaml(str(SELECT / "problem_unit_noise.yaml"))
    unit = (SELECT / "model_space_unit_noise.tsv").read_text().replace("M1_", "U1_")
    text = (SELECT / "model_space.tsv").read_text() + "".join(
        unit.splitlines(keepends=True)[1:]
    )
    answer = problem.select(
        text,
        method="brute_force",
        criterion="BIC",
        starts=2,
        problems={"problem_unit_noise.yaml": other},
    )
    problems = {c["id"]: c["problem"] for c in answer["candidates"]}
    assert problems["M1_3-000"] is None
    assert problems["U1_0-000"] == "problem_unit_noise.yaml"
    of = {c["id"]: c for c in answer["candidates"]}
    assert of["U1_0-000"]["n_estimated"] == 0
    assert of["U1_0-000"]["objective"] == pytest.approx(5.558597930767597, rel=1e-9)
    assert answer["selected"] == "M1_3-000"


def test_hierarchical_fits_select_the_model_of_the_fits_of_every_parameter() -> None:
    problem = petab.Problem.from_yaml(str(SELECT / "problem_hierarchical.yaml"))
    answer = problem.select(
        SELECT / "model_space.tsv", starts=4, seed=3, hierarchical=True
    )
    assert answer["hierarchical"] is True
    best = next(c for c in answer["candidates"] if c["id"] == answer["selected"])
    assert best["id"] == "M1_3-000"
    assert best["inner_parameters"] == ["sigma_x2"]
    assert best["n_estimated"] == 2
    assert best["criteria"]["AIC"] == pytest.approx(-4.705325991163438, rel=1e-6)
    store = results.Results(problem)
    store.add("select", answer)
    again = results.loads(store.dumps(), problem=problem).get("select")
    assert json.dumps(again, sort_keys=True) == json.dumps(answer, sort_keys=True)


def test_famos_selects_the_model_of_the_test_case_0009() -> None:
    """FAMoS of petab-select's test case 0009: the steps of its summary, its expected model."""
    famos = SELECT / "famos"
    problem = petab.Problem.from_yaml(str(famos / "problem.yaml"))
    request = json.loads((famos / "request.json").read_text())
    answer = problem.select(
        famos / "model_space.tsv",
        method="famos",
        criterion="AICc",
        start=famos / "predecessor_model.yaml",
        famos=request["famos"],
        starts=2,
        optimizer={"max_iterations": 1000},
    )
    steps = [(step["method"], len(step["candidates"])) for step in answer["steps"]]
    assert steps == [
        ("forward", 17),
        ("forward", 16),
        *[("backward", n) for n in range(16, 6, -1)],
        ("forward", 23),
        ("lateral", 168),
    ]
    assert answer["selected"] == "M-01000100001000010010000000010001"
    best = next(c for c in answer["candidates"] if c["id"] == answer["selected"])
    assert best["objective"] == pytest.approx(-862.3517925313981, rel=1e-8)
    assert best["criteria"]["AICc"] == pytest.approx(-1708.1109924702037, rel=1e-8)
    assert dict(zip(best["estimated"], best["x"], strict=True)) == pytest.approx(
        {
            "a_0ac_k08": 0.40850355273291267,
            "a_k05_k05k12": 30.888150959586138,
            "a_k12_k05k12": 8.267845459216893,
            "a_k16_k12k16": 10.424629099941777,
            "a_k05k12_k05k08k12": 4.872747603868694,
            "a_k12k16_k08k12k16": 33.03769174387633,
            "a_k08k12k16_4ac": 53.80106471593421,
            "a_b": 0.06675819571287103,
        },
        rel=1e-3,
    )
