"""The two forms of a column of a figure spec (`figure/1`).

A column of an element, an array of numbers in which `null` is a gap (the
`x` and `y` of a curve, the `low`, `high` and `median` of a band, ...), is
written either as a JSON array of numbers and `null`, or (since 0.78.0) as
the object `{"f64": "<base64>"}`: the base64 (RFC 4648, the standard
alphabet with its padding) of its doubles, each the 8 bytes of IEEE 754
binary64 in little endian order. Every finite double reads back bit for bit,
and a value which is not finite is a gap, written as the quiet NaN
`0x7ff8000000000000`. Every reader of the spec, the renderer, `plot.wasm` and
the JavaScript of a page, reads both forms.

`Chart.to_json` and `Chart.save` write a column of a line (a curve, a band,
an area) of at least `DENSE_COLUMN_LENGTH` values encoded, about 10.7 bytes
per value instead of the up to 24 of its decimal text, and the shorter
columns as arrays, so a small spec stays readable. `Chart.spec` gives the
arrays.
"""

from __future__ import annotations

import base64
import binascii
from collections.abc import Mapping, Sequence
from typing import Any

import numpy as np

__all__ = [
    "DENSE_COLUMN_LENGTH",
    "F64",
    "column_values",
    "encode_column",
    "is_encoded_column",
    "plain_spec",
]

F64 = "f64"
"""The key of the encoded form of a column, `{"f64": "<base64>"}`."""

DENSE_COLUMN_LENGTH = 64
"""The fewest values of a column of a line which `Chart.to_json` encodes."""


def encode_column(values: Sequence[float | None] | np.ndarray) -> dict[str, str]:
    """Get the encoded form of a column, `{"f64": "<base64>"}`.

    Args:
        values: the numbers, a gap `None` or a value which is not finite.

    Returns:
        The column whose base64 holds every finite double bit for bit and a
        gap as the quiet NaN `0x7ff8000000000000`.
    """
    array = np.asarray(
        [np.nan if v is None else v for v in values]
        if isinstance(values, list | tuple)
        else values,
        dtype=float,
    ).ravel()
    array = np.where(np.isfinite(array), array, np.nan).astype("<f8", copy=False)
    return {F64: base64.b64encode(array.tobytes()).decode("ascii")}


def is_encoded_column(value: Any) -> bool:
    """Whether a value of a spec is the encoded form of a column."""
    return isinstance(value, Mapping) and len(value) == 1 and F64 in value


def column_values(column: Sequence[float | None] | Mapping[str, str]) -> np.ndarray:
    """Get the numbers of a column of either form, a gap NaN.

    Args:
        column: an array of numbers and `None`, or `{"f64": "<base64>"}`.

    Returns:
        The doubles of the column, a new array.

    Raises:
        ValueError: for an object which is no encoded column, or a text
            which is no base64 of whole doubles.
    """
    if isinstance(column, Mapping):
        if set(column) != {F64} or not isinstance(column[F64], str):
            raise ValueError(
                f'A column is an array or {{"{F64}": "<base64>"}}, not an object '
                f"of the fields {sorted(column)}."
            )
        try:
            data = base64.b64decode(column[F64], validate=True)
        except binascii.Error as error:
            raise ValueError(f"`{F64}` is no base64 of doubles: {error}") from None
        if len(data) % 8:
            raise ValueError(
                f"`{F64}` holds {len(data)} bytes, which are no whole doubles of 8 bytes."
            )
        values = np.frombuffer(data, dtype="<f8").astype(float)
        values[~np.isfinite(values)] = np.nan
        return values
    return np.array([np.nan if v is None else v for v in column], dtype=float)


def _listed(values: np.ndarray) -> list[float | None]:
    """Get the numbers of a column as an array of the spec, a gap `None`."""
    numbers: list[float | None] = list(values.tolist())
    for i in np.flatnonzero(np.isnan(values)).tolist():
        numbers[i] = None
    return numbers


def plain_spec(spec: Any) -> Any:
    """Get a copy of a spec with every encoded column as an array.

    The arrays are those of `Chart.spec`: `plain_spec(json.loads(chart.to_json()))`
    equals `chart.spec()`.

    Args:
        spec: a `figure/1` spec, e.g. `json.loads` of a saved figure, or any
            part of one.

    Returns:
        The spec with every `{"f64": "<base64>"}` a list of numbers and `None`.
    """
    if is_encoded_column(spec):
        return _listed(column_values(spec))
    if isinstance(spec, Mapping):
        return {key: plain_spec(value) for key, value in spec.items()}
    if isinstance(spec, list):
        return [plain_spec(value) for value in spec]
    return spec
