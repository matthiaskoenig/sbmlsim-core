"""The page of the SBML Test Suite: the build its results are of, from its data alone.

`scripts/testsuite_data.py` runs the suite and writes `docs/data/testsuite.json` with the record
of the run; the line under the title of `docs/testsuite.md` and the note of its grid are
generated from that record, never typed.
"""

from __future__ import annotations

import copy
import importlib.util
import json
import re
import sys
from pathlib import Path
from types import ModuleType

import pytest

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "docs" / "data" / "testsuite.json"
PAGE = ROOT / "docs" / "testsuite.md"


def _load() -> ModuleType:
    spec = importlib.util.spec_from_file_location(
        "testsuite_data", ROOT / "scripts" / "testsuite_data.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


suite = _load()


def test_the_page_starts_with_the_build_the_data_records() -> None:
    data = suite.read_data(DATA)
    measured = data["measured"]
    lines = PAGE.read_text(encoding="utf-8").splitlines()
    assert lines[0] == "# Test suite"
    assert lines[2] == suite.BEGIN
    version = measured["sbmlsim_core_version"]
    assert lines[3].startswith(f"**Results of sbmlsim-core [{version}](")
    assert f"commit [{measured['commit'][:7]}](" in lines[3]
    assert measured["date"][:10] in lines[3]
    assert data["suite_commit"][:7] in lines[3]
    assert re.fullmatch(r"\d+\.\d+\.\d+", version)
    assert re.fullmatch(r"[0-9a-f]{40}", measured["commit"])
    assert measured["dirty"] is False


def test_the_line_of_the_page_is_the_one_of_the_committed_data() -> None:
    page = PAGE.read_text(encoding="utf-8")
    assert suite.render_page(page, suite.read_data(DATA)) == page


def test_the_grid_shows_the_build_of_its_data() -> None:
    page = PAGE.read_text(encoding="utf-8")
    for field in ("sbmlsim_core_version", "commit", "date"):
        assert f"run.{field}" in page


def test_the_counts_of_the_page_are_the_ones_of_the_data() -> None:
    data = suite.read_data(DATA)
    page = PAGE.read_text(encoding="utf-8")
    match = re.search(r"(\d+) of (\d+) cases pass", page)
    assert match is not None
    assert int(match.group(1)) == data["counts"]["pass"]
    assert int(match.group(2)) == data["n_cases"] == len(data["cases"])


@pytest.mark.parametrize("missing", [None, *suite.provenance.REQUIRED])
def test_data_without_the_record_of_its_run_is_refused(
    missing: str | None, tmp_path: Path
) -> None:
    broken = copy.deepcopy(json.loads(DATA.read_text(encoding="utf-8")))
    if missing is None:
        del broken["measured"]
    else:
        del broken["measured"][missing]
    path = tmp_path / "testsuite.json"
    path.write_text(json.dumps(broken), encoding="utf-8")
    with pytest.raises(ValueError, match="measured"):
        suite.read_data(path)
