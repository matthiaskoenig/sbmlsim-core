"""The conversions of the temperatures with an offset as pint computes them.

Writes `testdata/units_offset.json`, the fixture of the offset units of `sbmlsim-units`, from
the registry of sbmlsim (`sbmlsim.units.ureg`, the default definitions of pint and `none`,
`item` and `percent`), so it runs in the environment of sbmlsim:

    cd ../sbmlsim && uv run --no-sync python ../sbmlsim-core/scripts/units_offset.py \
        ../sbmlsim-core/testdata/units_offset.json

- `conversions`: values of a quantity converted with `ureg.Quantity(values, from).to(to)`, the
  path of sbmlsim for the value of a change, a pre-initialization or a dimension: an offset unit
  alone is a temperature, converted affinely, and an offset unit in a product, a quotient or a
  power is a temperature difference, `delta_degree_Celsius`;
- `differences`: the expressions which pint reads as a temperature difference, with their factor
  to the root units, their dimensions and the name pint gives their unit;
- `refused`: the conversions pint refuses, with the name of its error.
"""

import json
import sys
from pathlib import Path

import pint
from sbmlsim.units import ureg

VALUES = [37.0, -40.0, 0.0, 100.0, 36.6, 1e-3, -273.15, 451.0, 98.6, 310.15]

CONVERSIONS = [
    # a temperature with an offset into an absolute one and back
    ("degC", "kelvin"),
    ("degC", "K"),
    ("degC", "mK"),
    ("degC", "degR"),
    ("degC", "degF"),
    ("degC", "degC"),
    ("degF", "kelvin"),
    ("degF", "degC"),
    ("degF", "degR"),
    ("degF", "degF"),
    ("kelvin", "degC"),
    ("K", "degF"),
    ("mK", "degC"),
    ("degR", "degC"),
    ("degR", "degF"),
    # the names of pint for the same units
    ("°C", "K"),
    ("celsius", "K"),
    ("degreeC", "K"),
    ("degree_Celsius", "kelvin"),
    ("°F", "K"),
    ("fahrenheit", "degree_Celsius"),
    ("degree_Fahrenheit", "rankine"),
    # an offset unit alone after the others cancel, as pint's container cancels them
    ("(degC)", "K"),
    ("degC**1", "K"),
    ("degC*m/m", "K"),
    ("1*degC", "K"),
    # temperature differences: an offset unit in a product, a quotient or a power
    ("degC/min", "K/min"),
    ("degC/min", "K/hr"),
    ("degF/min", "K/min"),
    ("degC/min", "degF/min"),
    ("delta_degC", "K"),
    ("ΔdegF", "K"),
    ("delta_degF", "delta_degC"),
    ("kelvin*degC", "K**2"),
    ("1/degC", "1/K"),
    ("degC**2", "K**2"),
    ("delta_degC/min", "K/hr"),
    ("mK/s", "degC/hr"),
]

DIFFERENCES = [
    "degC/min",
    "degF/min",
    "degC**2",
    "1/degF",
    "kelvin*degC",
    "delta_degC",
    "delta_degree_Fahrenheit",
    "ΔdegC",
    "Δ°F",
    "delta_celsius",
    "mdelta_degC",
]

REFUSED = [
    # an offset unit under a prefix
    ("mdegC", "K"),
    ("kdegC", "K"),
    ("degC", "mdegC"),
    ("mdegC/min", "K/min"),
    # a temperature into a difference and back
    ("degC", "delta_degC"),
    ("delta_degC", "degC"),
    ("degF", "delta_degF"),
    # other dimensions
    ("degC", "kg"),
    ("degC", "K/min"),
    # an offset unit times a number
    ("2*degC", "K"),
]


def number(value: float) -> float | str:
    """A number of JSON, the text of python for one which is not finite."""
    return value if abs(value) != float("inf") and value == value else repr(value)


def conversion(source: str, target: str) -> dict:
    """The values converted by pint."""
    converted = ureg.Quantity(VALUES, source).to(target).magnitude
    return {
        "from": source,
        "to": target,
        "values": VALUES,
        "converted": [number(float(x)) for x in converted],
    }


def difference(expression: str) -> dict:
    """The factor, dimensions and name of a temperature difference."""
    quantity = ureg.Quantity(1, expression)
    root = quantity.to_root_units()
    return {
        "expression": expression,
        "factor_to_root": float(root.magnitude),
        "dimensions": {k: float(v) for k, v in root.dimensionality.items()},
        "named": str(quantity.units),
    }


def refused(source: str, target: str) -> dict:
    """The error of pint for a conversion it refuses."""
    try:
        if any(c.isdigit() for c in source):
            (ureg(source) * 1.0).to(target)
        else:
            ureg.Quantity(1.0, source).to(target)
    except Exception as err:
        return {"from": source, "to": target, "error": type(err).__name__}
    raise AssertionError(f"pint converts {source} to {target}")


def main(path: Path) -> None:
    """Writes the fixture."""
    fixture = {
        "pint": pint.__version__,
        "conversions": [conversion(s, t) for s, t in CONVERSIONS],
        "differences": [difference(e) for e in DIFFERENCES],
        "refused": [refused(s, t) for s, t in REFUSED],
    }
    text = json.dumps(fixture, indent=1, ensure_ascii=False) + "\n"
    path.write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
