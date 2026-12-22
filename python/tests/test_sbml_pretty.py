"""Lay out the text of a document: one element per line, the content as it is."""

import xml.etree.ElementTree as ET
from pathlib import Path

import pytest
import sbmlsim_core
from sbmlsim_core import sbml

CORE = "http://www.sbml.org/sbml/level3/version2/core"
COMP = "http://www.sbml.org/sbml/level3/version1/comp/version1"
MATH = "http://www.w3.org/1998/Math/MathML"
XHTML = "http://www.w3.org/1999/xhtml"
RDF = "http://www.w3.org/1999/02/22-rdf-syntax-ns#"
TESTDATA = Path(__file__).parents[2] / "testdata"
MODELS = sorted(
    path
    for folder in ("models", "model_units")
    for path in (TESTDATA / folder).glob("*.xml")
)

# a composition as an assembly leaves it: lists on one line, a blank line, tokens
# without spaces, the product a * b * (c * d), notes with inline elements and RDF
COMPOSED = (
    '<?xml version="1.0" encoding="UTF-8"?>\n'
    f'<sbml xmlns="{CORE}" xmlns:comp="{COMP}" level="3" version="2"'
    ' comp:required="true">\n'
    '<comp:listOfModelDefinitions><comp:modelDefinition id="sub"><listOfParameters>'
    '<parameter id="a" value="2" constant="true"/>'
    '<parameter id="b" value="3.0" constant="true"/>'
    '<parameter id="c" value="1e-3" constant="true"/>'
    '<parameter id="d" value="0.50" constant="true"/>'
    '<parameter metaid="meta_y" id="y" constant="false">'
    f'<notes><body xmlns="{XHTML}"><h1>Product</h1>'
    "<p>A <b>nested</b> <i>product</i>,  kept.</p><pre>  a\n    b</pre></body></notes>"
    f'<annotation><rdf:RDF xmlns:rdf="{RDF}"'
    ' xmlns:bqbiol="http://biomodels.net/biology-qualifiers/">'
    '<rdf:Description rdf:about="#meta_y"><bqbiol:is><rdf:Bag>'
    '<rdf:li rdf:resource="https://identifiers.org/sbo/SBO:0000002"/>'
    "</rdf:Bag></bqbiol:is></rdf:Description></rdf:RDF></annotation>"
    "</parameter></listOfParameters>\n\n"
    f'<listOfRules><assignmentRule variable="y"><math xmlns="{MATH}"><apply><plus/>'
    "<apply><times/><ci>a</ci><ci>b</ci><apply><times/><ci>c</ci><ci>d</ci></apply>"
    '</apply><cn type="e-notation">1.50<sep/>-3</cn></apply></math></assignmentRule>'
    "</listOfRules></comp:modelDefinition></comp:listOfModelDefinitions>\n"
    '<model id="top"><comp:listOfSubmodels>'
    '<comp:submodel comp:id="s1" comp:modelRef="sub"/>'
    '<comp:submodel comp:id="s2" comp:modelRef="sub"/>'
    "</comp:listOfSubmodels></model>\n</sbml>\n"
)

TOKENS = {f"{{{MATH}}}{name}" for name in ("ci", "cn", "csymbol")}


def canonical(text: str) -> list[object]:
    """The content of a document without its ignorable whitespace.

    Ignorable is the whitespace between the children of an element without text, and
    the whitespace around the text of a token of MathML. All other text is kept.
    """

    def element(node: ET.Element) -> list[object]:
        texts = [node.text or "", *(child.tail or "" for child in node)]
        if node.tag in TOKENS:
            texts = [part.strip(" \t\r\n") for part in texts]
        elif len(node) and not any(part.strip(" \t\r\n") for part in texts):
            texts = ["" for _ in texts]
        return [
            node.tag,
            list(node.attrib.items()),
            texts,
            [element(child) for child in node],
        ]

    return element(ET.fromstring(text.encode()))


def squeeze(text: str) -> str:
    """The text without whitespace: names, prefixes, declarations, values, numbers."""
    return "".join(text.split())


def check(plain: str, pretty: str, indent: int = 2) -> None:
    assert squeeze(pretty) == squeeze(plain)
    assert canonical(pretty) == canonical(plain)
    assert sbml.pretty_xml(pretty, indent=indent) == pretty
    assert pretty.startswith('<?xml version="1.0" encoding="UTF-8"?>\n')
    assert pretty.endswith(">\n") and not pretty.endswith("\n\n")


@pytest.mark.parametrize("path", MODELS, ids=lambda path: path.stem)
def test_models_keep_their_content(path: Path) -> None:
    text = path.read_text(encoding="utf-8")
    pretty = sbml.pretty_xml(text)
    assert canonical(pretty) == canonical(text)
    assert sbml.pretty_xml(pretty) == pretty
    assert sbml.pretty_xml(text.encode()) == pretty
    try:
        doc = sbml.CompDocument(text)
    except ValueError:
        # a model of Level 2, which the object model does not read
        return
    plain = doc.to_xml()
    assert doc.to_xml(None) == plain == doc.to_xml(indent=None)
    check(plain, doc.to_xml(2))
    assert doc.to_xml(indent=2) == pretty == sbml.pretty_xml(plain)
    assert sbml.CompDocument(pretty).to_xml(2) == pretty
    check(plain, doc.to_xml(4), indent=4)
    # the document is not changed by writing it laid out
    assert doc.to_xml() == plain


def test_models_are_found() -> None:
    assert len(MODELS) >= 20
    spt = (TESTDATA / "models" / "spt_liver_cell.xml").read_text(encoding="utf-8")
    assert "<notes>" in spt and "<rdf:RDF" in spt and "<math" in spt
    # the file of libSBML has one element per line already, so no line is joined or
    # split: what differs is the whitespace in front of a tag, at most
    pretty = sbml.pretty_xml(spt)
    lines = [line.strip() for line in spt.splitlines() if line.strip()]
    assert [line.strip() for line in pretty.splitlines()] == lines


def test_composition_and_flattened_model_are_laid_out() -> None:
    doc = sbml.CompDocument(COMPOSED)
    assert doc.to_xml() == COMPOSED
    pretty = doc.to_xml(indent=2)
    check(COMPOSED, pretty)
    assert max(map(len, pretty.splitlines())) < 200
    assert (
        "          <notes>\n"
        f'            <body xmlns="{XHTML}">\n'
        "              <h1>Product</h1>\n"
        "              <p>A <b>nested</b> <i>product</i>,  kept.</p>\n"
        "              <pre>  a\n    b</pre>\n"
        "            </body>\n"
        "          </notes>\n"
        "          <annotation>\n"
        f'            <rdf:RDF xmlns:rdf="{RDF}"'
        ' xmlns:bqbiol="http://biomodels.net/biology-qualifiers/">\n'
        '              <rdf:Description rdf:about="#meta_y">\n'
        "                <bqbiol:is>\n"
        "                  <rdf:Bag>\n"
    ) in pretty
    assert pretty.endswith("    </comp:listOfSubmodels>\n  </model>\n</sbml>\n")

    flat = doc.flatten()
    assert max(map(len, flat.splitlines())) > 500
    flat_pretty = doc.flatten(indent=2)
    check(sbml.CompDocument(flat).to_xml(), flat_pretty)
    assert flat_pretty == sbml.pretty_xml(flat)
    assert flat_pretty == sbml.flatten(COMPOSED, indent=2)
    assert flat_pretty == sbml.Document(COMPOSED).flatten(indent=2)
    assert flat_pretty == sbml.CompDocument(pretty).flatten(sources={}, indent=2)
    assert sbml.flatten(COMPOSED) == flat == sbml.flatten(COMPOSED, indent=None)
    assert max(map(len, flat_pretty.splitlines())) < 200
    assert "comp:" not in flat_pretty
    assert '      <parameter id="s1__a" value="2" constant="true"/>\n' in flat_pretty
    assert "<p>A <b>nested</b> <i>product</i>,  kept.</p>\n" in flat_pretty

    # the product a * b * (c * d) keeps its nesting, and no number is written anew
    assert (
        "            <apply>\n"
        "              <times/>\n"
        "              <ci> s2__a </ci>\n"
        "              <ci> s2__b </ci>\n"
        "              <apply>\n"
        "                <times/>\n"
        "                <ci> s2__c </ci>\n"
        "                <ci> s2__d </ci>\n"
        "              </apply>\n"
        "            </apply>\n"
        '            <cn type="e-notation"> 1.50 <sep/> -3 </cn>\n'
    ) in flat_pretty
    math = sbml.CompDocument(flat_pretty).math("s1__y", by="rule")
    assert math is not None
    formula = sbml.mathml_formula(math)
    assert "s1__a * s1__b * (s1__c * s1__d)" in formula
    plain_math = sbml.CompDocument(flat).math("s1__y", by="rule")
    assert plain_math is not None and sbml.mathml_formula(plain_math) == formula

    # both texts are the same model
    runtime = sbmlsim_core.Runtime()
    values = runtime.load_sbml(flat_pretty).initial_values()
    assert values == runtime.load_sbml(flat).initial_values()
    assert values["s1__y"] == pytest.approx(2 * 3.0 * (1e-3 * 0.5) + 1.5e-3)


def test_parts_which_are_set_are_laid_out() -> None:
    doc = sbml.CompDocument(COMPOSED)
    doc.add_element("parameter", "k", attributes={"value": "1", "constant": "true"})
    doc.set_notes(
        f'<body xmlns="{XHTML}"><p>a <b>rate</b></p><p>second</p></body>', "k"
    )
    pretty = doc.to_xml(2)
    check(doc.to_xml(), pretty)
    assert (
        "    <listOfParameters>\n"
        '      <parameter id="k" value="1" constant="true">\n'
        "        <notes>\n"
        f'          <body xmlns="{XHTML}">\n'
        "            <p>a <b>rate</b></p>\n"
        "            <p>second</p>\n"
        "          </body>\n"
        "        </notes>\n"
        "      </parameter>\n"
        "    </listOfParameters>\n"
    ) in pretty


def test_whitespace_with_a_meaning_is_kept() -> None:
    def body(text: str) -> str:
        pretty = sbml.pretty_xml(f'<r xmlns:h="{XHTML}">{text}</r>')
        assert sbml.pretty_xml(pretty) == pretty
        return pretty.split("\n", 2)[2]

    for kept in (
        "<a> x </a>",
        "<a>x<b><c/><d/></b> <e/>\n</a>",
        '<a xml:space="preserve"><b> <c/> </b></a>',
        "<h:p><h:b>a</h:b><h:i>b</h:i></h:p>",
        "<h:p><h:b>a</h:b> <h:i>b</h:i></h:p>",
        "<h:pre><h:p>a</h:p></h:pre>",
    ):
        assert body(kept) == f"  {kept}\n</r>\n"
    assert (
        body("<a><b/>\n\n<!-- c --></a>")
        == "  <a>\n    <b/>\n    <!-- c -->\n  </a>\n</r>\n"
    )
    assert sbml.pretty_xml("<a><b/></a>", indent=0).endswith("?>\n<a>\n<b/>\n</a>\n")
    assert sbml.pretty_xml("<a><b/></a>", indent=3).endswith("<a>\n   <b/>\n</a>\n")


def test_errors() -> None:
    with pytest.raises(ValueError):
        sbml.pretty_xml("<a><b></a>")
    with pytest.raises(OverflowError):
        sbml.pretty_xml("<a/>", indent=-1)
    with pytest.raises(OverflowError):
        sbml.CompDocument(COMPOSED).to_xml(256)
    with pytest.raises(TypeError):
        sbml.CompDocument(COMPOSED).flatten(2)  # ty: ignore[too-many-positional-arguments]
