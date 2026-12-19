"""Compare the validation CLI with python-libsbml on targeted Level 3 mutations."""

import argparse
import json
import subprocess
from collections.abc import Iterator
from pathlib import Path

import libsbml

MATH = 'xmlns="http://www.w3.org/1998/Math/MathML"'
COMPARTMENT = """<listOfCompartments><compartment id="c" size="1" spatialDimensions="3"
 units="litre" constant="false"/></listOfCompartments>"""
SPECIES = """<listOfSpecies><species id="s" compartment="c" initialAmount="1"
 substanceUnits="mole" constant="false" boundaryCondition="false"
 hasOnlySubstanceUnits="false"/></listOfSpecies>"""
PARAMETER = """<listOfParameters><parameter id="k" value="2" units="dimensionless"
 constant="false"/></listOfParameters>"""
BASE = COMPARTMENT + SPECIES + PARAMETER
PACKAGE = "http://www.sbml.org/sbml/level3/version1"


def document(
    body: str, version: int = 2, attributes: str = "", package: str = ""
) -> str:
    """Wrap a model body with explicit time and extent units."""
    return f"""<sbml xmlns="http://www.sbml.org/sbml/level3/version{version}/core"
    level="3" version="{version}" {package}>
    <model id="m" timeUnits="second" extentUnits="mole" {attributes}>{body}</model></sbml>"""


def cases() -> Iterator[tuple[str, str]]:
    """Include controls and repeated references to catch extra or missing findings."""
    for v in (1, 2):
        yield f"v{v} control", document(BASE, v)
        yield (
            f"v{v} conversion factors",
            document(
                BASE.replace('id="s"', 'id="s" conversionFactor="k"'),
                v,
                'conversionFactor="k"',
            ),
        )
        for attr, value in (("value", 2), ("initialAmount", 1), ("size", 1)):
            yield (
                f"v{v} empty {attr}",
                document(BASE.replace(f'{attr}="{value}"', f'{attr}=" "'), v),
            )
        fast = 'fast="false"' if v == 1 else ""
        law = f"""<listOfReactions><reaction id="r" reversible="true" {fast}>
        <kineticLaw><math {MATH}><apply><plus/><ci>s</ci><ci>s</ci></apply></math></kineticLaw>
        </reaction></listOfReactions>"""
        yield f"v{v} no participants", document(BASE + law, v)
        if v == 1:
            yield (
                "v1 structural precedence",
                document(
                    BASE
                    + law.replace(
                        "<apply><plus/><ci>s</ci><ci>s</ci></apply>", "<true/>"
                    ),
                    v,
                ),
            )
    for arg in ("<cn>2</cn>", "<ci>unknown</ci>", "<ci>s</ci>"):
        rules = f"""<listOfRules>
        <assignmentRule variable="c"><math {MATH}><ci>k</ci></math></assignmentRule>
        <assignmentRule variable="k"><math {MATH}><apply><csymbol encoding="text"
        definitionURL="http://www.sbml.org/sbml/symbols/rateOf">rateOf</csymbol>
        {arg}</apply></math></assignmentRule></listOfRules>"""
        yield f"rateOf {arg}", document(BASE + rules)
    yield (
        "comp metaIdRef",
        document(
            PARAMETER
            + """<c:listOfPorts>
      <c:port c:id="pt" c:metaIdRef="bad id"/></c:listOfPorts>""",
            1,
            package=f'xmlns:c="{PACKAGE}/comp/version1" c:required="true"',
        ),
    )
    uncertainty = """<d:listOfUncertainties><d:uncertainty d:id="1bad">
    <d:uncertParameter d:type="mean" d:value="2"/></d:uncertainty></d:listOfUncertainties>"""
    yield (
        "distrib uncertainty identifier",
        document(
            PARAMETER.replace("/>", f">{uncertainty}</parameter>"),
            1,
            package=f'xmlns:d="{PACKAGE}/distrib/version1" d:required="true"',
        ),
    )
    for tag in ("model", "reaction"):
        fbc = document(
            '<listOfReactions><reaction id="r" reversible="false"/></listOfReactions>',
            attributes='f:strict="false"',
            package=f'xmlns:f="{PACKAGE}/fbc/version2" f:required="false"',
        )
        yield (
            f"unknown fbc attribute on {tag}",
            fbc.replace(f"<{tag} ", f'<{tag} f:typo="x" '),
        )


def reference(xml: str) -> list[tuple[int, str]]:
    """Run strict unit checks and retain diagnostics emitted while reading."""
    doc = libsbml.readSBMLFromString(xml)
    doc.setConsistencyChecks(libsbml.LIBSBML_CAT_STRICT_UNITS_CONSISTENCY, True)
    doc.checkConsistency()
    return sorted(
        (err.getErrorId(), err.getSeverityAsString().lower())
        for err in (doc.getError(i) for i in range(doc.getNumErrors()))
    )


def main() -> None:
    """Compare the full multiset of diagnostic codes and severities."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    args = parser.parse_args()
    count = 0
    for name, xml in cases():
        expected = reference(xml)
        output = subprocess.check_output(
            [args.cli.resolve()],
            input=json.dumps({"op": "validate", "xml": xml}),
            text=True,
        )
        report = json.loads(output)["result"]
        actual = sorted((item["code"], item["severity"]) for item in report["findings"])
        if actual != expected or report["truncated"]:
            raise SystemExit(
                f"{name}: libSBML {expected}, Rust {actual}, truncated={report['truncated']}"
            )
        count += 1
    print(
        f"{count} diagnostic multisets match libSBML {libsbml.getLibSBMLDottedVersion()}"
    )


if __name__ == "__main__":
    main()
