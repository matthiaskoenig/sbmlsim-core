//! Exercise spatial arrays and geometry using the public validation API.
use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
use std::collections::HashMap;

fn codes(children: &str) -> Vec<u32> {
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" level="3" version="1"
      xmlns:s="http://www.sbml.org/sbml/level3/version1/spatial/version1" s:required="true">
      <model><s:geometry s:id="g" s:coordinateSystem="cartesian">
        <s:listOfCoordinateComponents>
          <s:coordinateComponent s:id="axis" s:type="cartesianX" s:unit="metre">
            <s:boundaryMin s:id="a" s:value="0"/><s:boundaryMax s:id="b" s:value="0"/>
          </s:coordinateComponent>
        </s:listOfCoordinateComponents>
        {children}
      </s:geometry></model></sbml>"#
    );
    let r =
        validate_with_options(&xml, &HashMap::new(), ValidationOptions::specification()).unwrap();
    r.findings
        .iter()
        .filter(|f| f.package == Some("spatial"))
        .map(|f| f.code)
        .collect()
}

#[test]
fn sampled_data_type_and_length() {
    let data = r#"<s:listOfSampledFields><s:sampledField s:id="f" s:compression="uncompressed" s:dataType="uint" s:numSamples1="4" s:interpolationType="linear" s:samplesLength="4">0 1; 2,3</s:sampledField></s:listOfSampledFields>"#;
    assert!(codes(data).is_empty());
    let errors = codes(&data.replace("0 1; 2,3", "-1; 0.25"));
    for code in [1221653, 1221656, 1221657] {
        assert!(errors.contains(&code));
    }
    let compressed = data
        .replace("uncompressed", "deflated")
        .replace("0 1; 2,3", "-1; 0.25");
    let errors = codes(&compressed);
    assert!(errors.contains(&1221654) && errors.contains(&1221658));
}

#[test]
fn mesh_indices_and_orientation() {
    let data = r#"<s:listOfGeometryDefinitions><s:parametricGeometry s:id="p" s:isActive="true">
      <s:spatialPoints s:id="points" s:compression="uncompressed" s:arrayDataLength="4">0 1 2 3</s:spatialPoints>
      <s:listOfParametricObjects><s:parametricObject s:id="t" s:polygonType="triangle" s:domainType="missing" s:pointIndexLength="6" s:compression="uncompressed">0 1 2; 0 1 4</s:parametricObject></s:listOfParametricObjects>
      </s:parametricGeometry></s:listOfGeometryDefinitions>"#;
    let errors = codes(data);
    for code in [1222050, 1222105, 1222155, 1222156] {
        assert!(errors.contains(&code), "{errors:?}");
    }
    let errors = codes(&data.replace("0 1 4", "1 0 3"));
    assert!(!errors.contains(&1222155) && !errors.contains(&1222156));
}
