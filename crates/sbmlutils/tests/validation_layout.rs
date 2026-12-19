//! Model-wide and per-layout identifiers, typed geometry and scoped references.
use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
use std::collections::HashMap;
const MODEL: &str = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2" xmlns:l="http://www.sbml.org/sbml/level3/version1/layout/version1" l:required="false" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<model id="m"><listOfCompartments><compartment id="c" constant="true" size="1" metaid="c_ref" units="litre" spatialDimensions="3"/></listOfCompartments>
<l:listOfLayouts><l:layout l:id="diagram">
<l:dimensions l:width="25" l:height="25"/>
<l:listOfCompartmentGlyphs><l:compartmentGlyph l:id="cg" l:compartment="c" l:metaidRef="c_ref">
<l:boundingBox><l:position l:x="0" l:y="0"/><l:dimensions l:width="12" l:height="12"/></l:boundingBox>
</l:compartmentGlyph></l:listOfCompartmentGlyphs>
<l:listOfAdditionalGraphicalObjects><l:generalGlyph l:id="gg" l:reference="c">
<l:curve><l:listOfCurveSegments><l:curveSegment xsi:type="LineSegment">
<l:start l:x="1" l:y="1"/><l:end l:x="3" l:y="3"/></l:curveSegment></l:listOfCurveSegments></l:curve>
</l:generalGlyph></l:listOfAdditionalGraphicalObjects>
</l:layout></l:listOfLayouts></model></sbml>"#;

fn codes(xml: &str) -> Vec<u32> {
    validate_with_options(
        xml,
        &HashMap::new(),
        ValidationOptions {
            specification: true,
            ..ValidationOptions::full()
        },
    )
    .unwrap()
    .findings
    .into_iter()
    .map(|f| f.code)
    .collect()
}

#[test]
fn layout_validation() {
    assert!(codes(MODEL).is_empty(), "{:?}", codes(MODEL));
    for (from, to, code) in [
        ("l:id=\"cg\"", "l:id=\"c\"", 6010301),
        ("l:id=\"cg\"", "l:id=\"1cg\"", 6010302),
        ("l:compartment=\"c\"", "l:compartment=\"m\"", 6020508),
        ("l:metaidRef=\"c_ref\"", "l:metaidRef=\"wrong\"", 6020506),
        ("l:width=\"12\"", "l:width=\"bad\"", 6021704),
        ("l:height=\"12\"", "l:height=\"12\" l:depth=\"1\"", 6021305),
        ("l:x=\"1\"", "l:x=\"invalid\"", 6021204),
        ("l:y=\"3\"", "", 6021203),
        ("xsi:type=\"LineSegment\"", "", 6010401),
        ("LineSegment", "Unknown", 6010402),
        ("LineSegment", "CubicBezier", 6021603),
        ("<l:end l:x=\"3\" l:y=\"3\"/>", "", 6021503),
        (
            "<l:dimensions l:width=\"25\" l:height=\"25\"/>",
            "",
            6020315,
        ),
    ] {
        let result = codes(&MODEL.replace(from, to));
        assert!(result.contains(&code), "{from} => {result:?}");
    }
}

#[test]
fn glyphs_must_reference_their_own_layout() {
    let second = r#"<l:layout l:id="another"><l:dimensions l:width="2" l:height="2"/><l:listOfAdditionalGraphicalObjects>
    <l:generalGlyph l:id="g"><l:listOfReferenceGlyphs><l:referenceGlyph l:id="ref" l:glyph="cg"/></l:listOfReferenceGlyphs></l:generalGlyph>
    </l:listOfAdditionalGraphicalObjects></l:layout>"#;
    let xml = MODEL.replace("</l:listOfLayouts>", &format!("{second}</l:listOfLayouts>"));
    assert!(codes(&xml).contains(&6021111));
    assert!(!codes(&xml.replace("l:glyph=\"cg\"", "l:glyph=\"g\"")).contains(&6021111));
}
