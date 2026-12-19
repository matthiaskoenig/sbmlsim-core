use sbmlsim_utils::validate::validate;

fn render_codes(xml: &str) -> Vec<u32> {
    let document = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" level="3" version="1"
             xmlns:l="http://www.sbml.org/sbml/level3/version1/layout/version1" l:required="false"
             xmlns:r="http://www.sbml.org/sbml/level3/version1/render/version1" r:required="false">
          <model><l:listOfLayouts><l:layout l:id="layout">
            <l:dimensions l:width="100" l:height="80"/>
            <r:listOfRenderInformation>{xml}</r:listOfRenderInformation>
          </l:layout></l:listOfLayouts></model>
        </sbml>"#
    );
    validate(&document)
        .unwrap()
        .findings
        .into_iter()
        .map(|f| f.code)
        .filter(|code| (1_300_000..1_400_000).contains(code))
        .collect()
}

#[test]
fn forward_references_and_relative_coordinates() {
    let valid = r#"<r:renderInformation r:id="local" r:referenceRenderInformation="other">
        <r:listOfStyles><r:style r:idList="glyph"><r:g r:stroke-width="1" r:endHead="arrow">
            <r:rectangle r:x="1e-3+2%" r:y="-4%" r:width="12" r:height="20%"/>
        </r:g></r:style></r:listOfStyles>
        </r:renderInformation><r:renderInformation r:id="other">
        <r:listOfLineEndings><r:lineEnding r:id="arrow"><r:g/></r:lineEnding></r:listOfLineEndings>
        </r:renderInformation>"#;
    assert!(render_codes(valid).is_empty());
    assert_eq!(render_codes(&valid.replace("1e-3+2%", "12%%")), [1321904]);
    assert_eq!(
        render_codes(&valid.replace("r:id=\"arrow\"", "r:id=\"triangle\"")),
        [1321106]
    );
    assert_eq!(
        render_codes(&valid.replace("r:id=\"other\"", "r:id=\"base\"")),
        [1322908]
    );
}

#[test]
fn gradients_and_style_attributes() {
    let codes = render_codes(
        r#"<r:renderInformation r:id="local">
        <r:listOfGradientDefinitions><r:linearGradient r:id="grad" r:spreadMethod="offset">
          <r:stop r:offset="50px" r:stop-color="white"/>
        </r:linearGradient></r:listOfGradientDefinitions>
        <r:listOfStyles><r:style><r:g r:fill-rule="invalid" r:stroke-width="4px"/></r:style></r:listOfStyles>
        </r:renderInformation>"#,
    );
    for code in [1320906, 1321005, 1322705, 1322605] {
        assert!(codes.contains(&code), "{codes:?}");
    }
}

#[test]
fn lists_and_required_attributes_ignore_embedded_examples() {
    let codes = render_codes(
        r#"<r:renderInformation r:id="local">
        <annotation><r:ellipse/></annotation>
        <r:listOfColorDefinitions><r:colorDefinition r:id="orange"/></r:listOfColorDefinitions>
        <r:listOfStyles/>
        </r:renderInformation>"#,
    );
    assert_eq!(codes, [1320503, 1321504]);
}
