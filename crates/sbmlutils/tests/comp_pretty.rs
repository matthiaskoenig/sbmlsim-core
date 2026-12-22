//! The laid out text of a document: `CompDocument::to_xml_pretty`, `flatten_pretty` and
//! `pretty_xml`.

use sbmlsim_utils::comp::{CompDocument, ModelId, Target, pretty_xml};
use sbmlsim_utils::formula;
use std::collections::HashMap;
use std::path::PathBuf;

const MATHML: &str = "http://www.w3.org/1998/Math/MathML";

/// A composition as an assembly leaves it: the model definition and the lists of the model
/// on one line each, a blank line, tokens without spaces, the product `a * b * (c * d)`,
/// notes with inline elements and an RDF annotation.
const COMPOSED: &str = concat!(
    r##"<?xml version="1.0" encoding="UTF-8"?>
<!-- a composition -->
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="2" comp:required="true">
<comp:listOfModelDefinitions><comp:modelDefinition id="sub">"##,
    r##"<listOfParameters><parameter id="a" value="2" constant="true"/><parameter id="b" value="3.0" constant="true"/>"##,
    r##"<parameter id="c" value="1e-3" constant="true"/><parameter id="d" value="0.50" constant="true"/>"##,
    r##"<parameter metaid="meta_y" id="y" constant="false">"##,
    r##"<notes><body xmlns="http://www.w3.org/1999/xhtml"><h1>Product</h1><p>A <b>nested</b> <i>product</i>,  kept.</p><p><b>a</b> <i>b</i></p><pre>  a
    b</pre><ul><li>one</li><li><p>two</p></li></ul></body></notes>"##,
    r##"<annotation><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:bqbiol="http://biomodels.net/biology-qualifiers/"><rdf:Description rdf:about="#meta_y"><bqbiol:is><rdf:Bag><rdf:li rdf:resource="https://identifiers.org/sbo/SBO:0000002"/></rdf:Bag></bqbiol:is></rdf:Description></rdf:RDF></annotation>"##,
    r##"</parameter></listOfParameters>

"##,
    r##"<listOfRules><assignmentRule variable="y"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><apply><times/><ci>a</ci><ci>b</ci><apply><times/><ci>c</ci><ci>d</ci></apply></apply><cn type="e-notation">1.50<sep/>-3</cn><cn>  0.10 </cn><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol></apply></math></assignmentRule></listOfRules>"##,
    r##"</comp:modelDefinition></comp:listOfModelDefinitions>
<model id="top"><comp:listOfSubmodels><comp:submodel comp:id="s1" comp:modelRef="sub"/><comp:submodel comp:id="s2" comp:modelRef="sub"/></comp:listOfSubmodels></model>
</sbml>
"##
);

/// The text without its whitespace: names, prefixes, declarations, the order of attributes,
/// values and numbers as they are written.
fn squeeze(xml: &str) -> String {
    xml.chars().filter(|c| !c.is_ascii_whitespace()).collect()
}

fn blank(text: &str) -> bool {
    text.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
}

/// The canonical form of a document without its ignorable whitespace: the whitespace between
/// the children of an element without text, and around the text of a token of MathML. All
/// other text is kept as it is.
fn canonical(xml: &str) -> String {
    fn node(n: roxmltree::Node, out: &mut String) {
        if n.is_comment() {
            out.push_str(&format!("<!--{}-->", n.text().unwrap_or_default()));
        } else if let Some(pi) = n.pi() {
            out.push_str(&format!("<?{} {:?}?>", pi.target, pi.value));
        } else if n.is_element() {
            let tag = n.tag_name();
            out.push_str(&format!(
                "<{{{}}}{}",
                tag.namespace().unwrap_or(""),
                tag.name()
            ));
            for ns in n.namespaces() {
                out.push_str(&format!(
                    " xmlns:{}={:?}",
                    ns.name().unwrap_or(""),
                    ns.uri()
                ));
            }
            for a in n.attributes() {
                let ns = a.namespace().unwrap_or("");
                out.push_str(&format!(" {{{ns}}}{}={:?}", a.name(), a.value()));
            }
            out.push('>');
            let token =
                tag.namespace() == Some(MATHML) && matches!(tag.name(), "ci" | "cn" | "csymbol");
            let text = n
                .children()
                .any(|c| c.is_text() && !blank(c.text().unwrap_or_default()));
            let nodes = n.children().any(|c| !c.is_text());
            for child in n.children() {
                match child.text().filter(|_| child.is_text()) {
                    Some(t) if token => out.push_str(&format!("[{}]", t.trim())),
                    Some(t) if blank(t) && nodes && !text => {}
                    Some(t) => out.push_str(&format!("[{t}]")),
                    None => node(child, out),
                }
            }
            out.push_str("</>");
        }
    }
    let doc = roxmltree::Document::parse(xml).unwrap();
    let mut out = String::new();
    for child in doc.root().children() {
        node(child, &mut out);
    }
    out
}

/// What a laid out text has to keep, and that it is a fixed point.
fn check(plain: &str, pretty: &str, indent: u8) {
    assert_eq!(squeeze(pretty), squeeze(plain));
    assert_eq!(canonical(pretty), canonical(plain));
    assert_eq!(pretty_xml(pretty, indent).unwrap(), pretty);
    assert!(pretty.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"));
    assert!(pretty.ends_with(">\n") && !pretty.ends_with("\n\n"));
    assert!(!pretty.contains("\n\n") || plain.contains("\n\n"));
}

fn testdata() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let mut files = Vec::new();
    for dir in ["models", "model_units"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "xml") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[test]
fn the_models_of_the_test_data_keep_their_content() {
    let mut documents = 0;
    for path in testdata() {
        let text = std::fs::read_to_string(&path).unwrap();
        // every model as a text, and the ones of Level 3 Version 1 and 2 as a document
        for indent in [2, 4, 0] {
            let pretty = pretty_xml(&text, indent).unwrap();
            assert_eq!(canonical(&pretty), canonical(&text), "{path:?}");
            assert_eq!(pretty_xml(&pretty, indent).unwrap(), pretty, "{path:?}");
        }
        let Ok(doc) = CompDocument::parse(&text) else {
            continue;
        };
        documents += 1;
        let plain = doc.to_xml();
        let pretty = doc.to_xml_pretty(2);
        check(&plain, &pretty, 2);
        assert_eq!(pretty, pretty_xml(&plain, 2).unwrap());
        assert_eq!(
            CompDocument::parse(&pretty).unwrap().to_xml_pretty(2),
            pretty
        );
        // the document is not changed by writing it laid out
        assert_eq!(doc.to_xml(), plain);
    }
    assert!(documents >= 20, "{documents} documents");
}

#[test]
fn a_model_with_notes_annotations_and_math_is_laid_out_as_libsbml_writes_it() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/models");
    let text = std::fs::read_to_string(path.join("spt_liver_cell.xml")).unwrap();
    let pretty = pretty_xml(&text, 2).unwrap();
    assert!(text.contains("<notes>") && text.contains("<rdf:RDF") && text.contains("<math"));
    // the file of libSBML has one element per line already: what differs is whitespace in
    // front of a tag, at most
    let lines = |xml: &str| -> Vec<String> {
        xml.lines()
            .map(|line| line.trim().to_owned())
            .filter(|line| !line.is_empty())
            .collect()
    };
    assert_eq!(lines(&pretty).join(""), lines(&text).join(""));
    for line in pretty.lines().filter(|line| line.contains("<ci>")) {
        assert!(line.trim_start().starts_with("<ci> ") && line.ends_with(" </ci>"));
    }
}

#[test]
fn a_composition_and_its_flattened_model_are_laid_out() {
    let doc = CompDocument::parse(COMPOSED).unwrap();
    let plain = doc.to_xml();
    assert_eq!(plain, COMPOSED);
    let pretty = doc.to_xml_pretty(2);
    check(&plain, &pretty, 2);

    let notes = concat!(
        "        <parameter metaid=\"meta_y\" id=\"y\" constant=\"false\">\n",
        "          <notes>\n",
        "            <body xmlns=\"http://www.w3.org/1999/xhtml\">\n",
        "              <h1>Product</h1>\n",
        "              <p>A <b>nested</b> <i>product</i>,  kept.</p>\n",
        "              <p><b>a</b> <i>b</i></p>\n",
        "              <pre>  a\n    b</pre>\n",
        "              <ul>\n",
        "                <li>one</li>\n",
        "                <li>\n",
        "                  <p>two</p>\n",
        "                </li>\n",
        "              </ul>\n",
        "            </body>\n",
        "          </notes>\n",
        "          <annotation>\n",
        "            <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns:bqbiol=\"http://biomodels.net/biology-qualifiers/\">\n",
        "              <rdf:Description rdf:about=\"#meta_y\">\n",
        "                <bqbiol:is>\n",
        "                  <rdf:Bag>\n",
        "                    <rdf:li rdf:resource=\"https://identifiers.org/sbo/SBO:0000002\"/>\n",
        "                  </rdf:Bag>\n",
        "                </bqbiol:is>\n",
        "              </rdf:Description>\n",
        "            </rdf:RDF>\n",
        "          </annotation>\n",
        "        </parameter>\n",
    );
    assert!(pretty.contains(notes), "{pretty}");
    let math = concat!(
        "        <assignmentRule variable=\"y\">\n",
        "          <math xmlns=\"http://www.w3.org/1998/Math/MathML\">\n",
        "            <apply>\n",
        "              <plus/>\n",
        "              <apply>\n",
        "                <times/>\n",
        "                <ci> a </ci>\n",
        "                <ci> b </ci>\n",
        "                <apply>\n",
        "                  <times/>\n",
        "                  <ci> c </ci>\n",
        "                  <ci> d </ci>\n",
        "                </apply>\n",
        "              </apply>\n",
        "              <cn type=\"e-notation\"> 1.50 <sep/> -3 </cn>\n",
        "              <cn> 0.10 </cn>\n",
        "              <csymbol encoding=\"text\" definitionURL=\"http://www.sbml.org/sbml/symbols/time\"> t </csymbol>\n",
        "            </apply>\n",
        "          </math>\n",
        "        </assignmentRule>\n",
    );
    assert!(pretty.contains(math), "{pretty}");
    assert!(pretty.starts_with(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- a composition -->\n<sbml xmlns="
    ));
    assert!(pretty.ends_with("    </comp:listOfSubmodels>\n  </model>\n</sbml>\n"));
    assert!(pretty.lines().all(|line| line.len() < 200));

    // the flattened model: the same text as the flattening, laid out
    let sources = HashMap::new();
    let flat = doc.flatten(&sources).unwrap();
    assert!(flat.lines().any(|line| line.len() > 500));
    let flat_pretty = doc.flatten_pretty(&sources, 2).unwrap();
    check(
        &CompDocument::parse(&flat).unwrap().to_xml(),
        &flat_pretty,
        2,
    );
    assert_eq!(flat_pretty, pretty_xml(&flat, 2).unwrap());
    assert_eq!(
        CompDocument::parse(&pretty)
            .unwrap()
            .flatten_pretty(&sources, 2)
            .unwrap(),
        flat_pretty
    );
    assert!(
        flat_pretty.contains("      <parameter id=\"s1__a\" value=\"2\" constant=\"true\"/>\n")
    );
    assert!(flat_pretty.contains("<p>A <b>nested</b> <i>product</i>,  kept.</p>\n"));
    assert!(flat_pretty.contains("<pre>  a\n    b</pre>\n"));
    assert!(flat_pretty.lines().all(|line| line.len() < 200));

    // the product keeps its nesting, in the text and as it is read
    let nested = concat!(
        "            <apply>\n",
        "              <times/>\n",
        "              <ci> s2__a </ci>\n",
        "              <ci> s2__b </ci>\n",
        "              <apply>\n",
        "                <times/>\n",
        "                <ci> s2__c </ci>\n",
        "                <ci> s2__d </ci>\n",
        "              </apply>\n",
        "            </apply>\n",
        "            <cn type=\"e-notation\"> 1.50 <sep/> -3 </cn>\n",
        "            <cn> 0.10 </cn>\n",
    );
    assert!(flat_pretty.contains(nested), "{flat_pretty}");
    let math = |xml: &str| {
        let doc = CompDocument::parse(xml).unwrap();
        let math = doc.math(ModelId::Main, Target::Rule("s1__y")).unwrap();
        formula::infix(&math.unwrap()).unwrap()
    };
    assert_eq!(math(&flat_pretty), math(&flat));
    assert!(
        math(&flat).contains("s1__a * s1__b * (s1__c * s1__d)"),
        "{}",
        math(&flat)
    );
}

#[test]
fn whitespace_with_a_meaning_is_kept() {
    let lay = |body: &str| {
        let pretty = pretty_xml(
            &format!("<r xmlns:h=\"http://www.w3.org/1999/xhtml\">{body}</r>"),
            2,
        );
        let pretty = pretty.unwrap();
        let start = pretty.find("<r").unwrap();
        assert_eq!(pretty_xml(&pretty, 2).unwrap(), pretty);
        pretty[start..].to_owned()
    };
    let open = "<r xmlns:h=\"http://www.w3.org/1999/xhtml\">";
    let kept = |body: &str| assert_eq!(lay(body), format!("{open}\n  {body}\n</r>\n"), "{body}");
    // text only, also blank text, and mixed content with everything in it
    kept("<a> x </a>");
    kept("<a>\n  x\n</a>");
    kept("<a> </a>");
    kept("<a>x<b><c/><d/></b> <e/>\n</a>");
    // xml:space, with everything in the element
    kept("<a xml:space=\"preserve\"><b> <c/> </b></a>");
    kept("<a xml:space=\"preserve\"> <b xml:space=\"default\"><c/></b></a>");
    assert_eq!(
        lay("<a xml:space=\"default\"><b/></a>"),
        format!("{open}\n  <a xml:space=\"default\">\n    <b/>\n  </a>\n</r>\n")
    );
    // XHTML: inline elements, an element of another namespace, and pre
    kept("<h:p><h:b>a</h:b><h:i>b</h:i></h:p>");
    kept("<h:p><h:b>a</h:b> <h:i>b</h:i></h:p>");
    kept("<h:div><h:p>a</h:p><h:span>b</h:span></h:div>");
    kept("<h:p><m/></h:p>");
    kept("<h:pre><h:p>a</h:p></h:pre>");
    kept("<notes><h:b>a</h:b><h:p>b</h:p></notes>");
    assert_eq!(
        lay("<h:div><h:p>a</h:p><h:hr/></h:div>"),
        format!("{open}\n  <h:div>\n    <h:p>a</h:p>\n    <h:hr/>\n  </h:div>\n</r>\n")
    );
    // a token of MathML with something else than text is kept, a no-break space is text
    let math = |body: &str| format!("<math xmlns=\"{MATHML}\">{body}</math>");
    for token in ["<ci>x<!-- c --></ci>", "<ci> </ci>", "<mtext> x </mtext>"] {
        let laid = format!("{open}\n  <math xmlns=\"{MATHML}\">\n    {token}\n  </math>\n</r>\n");
        assert_eq!(lay(&math(token)), laid);
    }
    assert_eq!(
        lay(&math("<ci>\n x\u{a0}</ci><cn>1<sep/></cn><ci/>")),
        format!(
            "{open}\n  <math xmlns=\"{MATHML}\">\n    <ci> x\u{a0} </ci>\n    <cn> 1 <sep/> </cn>\n    <ci/>\n  </math>\n</r>\n"
        )
    );
    // comments and processing instructions get a line each, escapes stay escapes
    assert_eq!(
        lay("<a b=\"&lt;&#10;\"><!-- c --><?p i?><d>&amp;&lt;</d></a>"),
        format!(
            "{open}\n  <a b=\"&lt;&#10;\">\n    <!-- c -->\n    <?p i?>\n    <d>&amp;&lt;</d>\n  </a>\n</r>\n"
        )
    );
}

#[test]
fn the_parts_which_are_set_are_laid_out() {
    let mut doc = CompDocument::parse(COMPOSED).unwrap();
    doc.add_element(
        ModelId::Main,
        "parameter",
        "k",
        &[("value", "1"), ("constant", "true")],
    )
    .unwrap();
    doc.set_notes(
        ModelId::Main,
        Some(Target::Id("k")),
        Some(
            "<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>a <b>rate</b></p><p>second</p></body>",
        ),
    )
    .unwrap();
    let plain = doc.to_xml();
    let pretty = doc.to_xml_pretty(2);
    check(&plain, &pretty, 2);
    let expected = concat!(
        "    <listOfParameters>\n",
        "      <parameter id=\"k\" value=\"1\" constant=\"true\">\n",
        "        <notes>\n",
        "          <body xmlns=\"http://www.w3.org/1999/xhtml\">\n",
        "            <p>a <b>rate</b></p>\n",
        "            <p>second</p>\n",
        "          </body>\n",
        "        </notes>\n",
        "      </parameter>\n",
        "    </listOfParameters>\n",
    );
    assert!(pretty.contains(expected), "{pretty}");
    // four spaces: every line of an element is indented twice as far
    let wide = doc.to_xml_pretty(4);
    check(&plain, &wide, 4);
    let margin = |line: &str| line.len() - line.trim_start_matches(' ').len();
    assert_eq!(wide.lines().count(), pretty.lines().count());
    for (wide, narrow) in wide.lines().zip(pretty.lines()) {
        assert_eq!(wide.trim_start_matches(' '), narrow.trim_start_matches(' '));
        if narrow.trim_start_matches(' ').starts_with('<') {
            assert_eq!(margin(wide), 2 * margin(narrow), "{narrow}");
        }
    }
    assert_eq!(squeeze(&doc.to_xml_pretty(0)), squeeze(&plain));
    assert!(
        doc.to_xml_pretty(0)
            .lines()
            .all(|line| !line.starts_with(" <"))
    );
    assert!(pretty_xml("<a><b></a>", 2).is_err());
}
