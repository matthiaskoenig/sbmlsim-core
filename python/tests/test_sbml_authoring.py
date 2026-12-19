"""Generate and edit SBML with only the simulation wheel."""

import pytest
from sbmlsim_core import sbml


def test_model_generation_and_edits() -> None:
    assert sbml.CONTRACT == "sbmlutils/1"
    xml = sbml.build(
        {"id": "m", "parameters": [{"id": "k", "value": 2, "units": "second"}]}
    )
    updated = sbml.edit(xml.encode(), [{"op": "set_parameter", "id": "k", "value": 7}])
    assert sbml.inspect(xml)["parameters"][0]["value"] == 2
    assert sbml.summary(updated)["parameters"] == 1
    assert sbml.decode(updated)["parameters"][0]["value"] == 7
    assert sbml.validate(updated)["findings"] == []
    merged = sbml.merge([sbml.decode(updated), {"id": "new"}])
    assert sbml.summary(merged)["id"] == "new"
    with pytest.raises(ValueError):
        sbml.edit(updated, [{"op": "set_name", "id": "absent", "name": "new"}])
