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
        problem.select(space, method="famos")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="no criterion"):
        problem.select(space, criterion="DIC")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="max_models"):
        problem.select(space, max_models=4)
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
