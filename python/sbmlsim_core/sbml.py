"""Generate and edit SBML with the portable sbmlutils/1 interface."""

from ._core import sbml as _native

CONTRACT = _native.CONTRACT
__version__ = _native.__version__
build = _native.build
merge = _native.merge
edit = _native.edit
inspect = _native.inspect
summary = _native.summary
decode = _native.decode
validate = _native.validate
run = _native.run
decode_document = _native.decode_document
parse_equation = _native.parse_equation
parse_unit = _native.parse_unit
formula_mathml = _native.formula_mathml
