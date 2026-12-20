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

fn compress(data: &[u8], gzip: bool) -> Vec<u8> {
    use flate2::write::{GzEncoder, ZlibEncoder};
    use std::io::Write;
    if gzip {
        let mut writer = GzEncoder::new(Vec::new(), Default::default());
        writer.write_all(data).unwrap();
        writer.finish().unwrap()
    } else {
        let mut writer = ZlibEncoder::new(Vec::new(), Default::default());
        writer.write_all(data).unwrap();
        writer.finish().unwrap()
    }
}

fn field(data: &[u8], signed: bool) -> String {
    let len = data.len();
    let samples = data
        .iter()
        .map(|&v| {
            if signed {
                (v as i8).to_string()
            } else {
                v.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        r#"<s:listOfSampledFields><s:sampledField s:id="f" s:compression="deflated" s:dataType="uint" s:numSamples1="2" s:interpolationType="linear" s:samplesLength="{len}">{samples}</s:sampledField></s:listOfSampledFields>"#
    )
}

#[test]
fn validate_deflated_samples_and_stream_integrity() {
    for gzip in [true, false] {
        let mut stream = compress(b"0 1", gzip);
        assert!(codes(&field(&stream, !gzip)).is_empty());
        let errors = codes(&field(&compress(b"0 -1.5", gzip), !gzip));
        for code in [1221656, 1221657] {
            assert!(errors.contains(&code), "{errors:?}");
        }
        assert!(codes(&field(&compress(b"0", gzip), !gzip)).contains(&1221608));
        stream.pop();
        assert!(
            codes(&field(&stream, !gzip)).contains(&1221607),
            "gzip={gzip}"
        );
    }
}

#[test]
fn deflated_mesh_uses_decoded_coordinates_and_indices() {
    let mut xml = String::from(
        r#"<s:listOfGeometryDefinitions><s:parametricGeometry s:id="p" s:isActive="true">"#,
    );
    let point_bytes = compress(b"0 1 2 3", true);
    let indices = compress(b"0 1 4; 4 0 1", true);
    let text = |v: &[u8]| v.iter().map(u8::to_string).collect::<Vec<_>>().join(" ");
    xml.push_str(&format!(r#"<s:spatialPoints s:id="points" s:compression="deflated" s:arrayDataLength="{}">{}</s:spatialPoints>
      <s:listOfParametricObjects><s:parametricObject s:id="t" s:polygonType="triangle" s:domainType="missing" s:pointIndexLength="{}" s:compression="deflated">{}</s:parametricObject></s:listOfParametricObjects>
      </s:parametricGeometry></s:listOfGeometryDefinitions>"#, point_bytes.len(),text(&point_bytes),indices.len(),text(&indices)));
    let errors = codes(&xml);
    for code in [1222155, 1222157] {
        assert!(errors.contains(&code), "{errors:?}");
    }
}

#[test]
fn analytic_volumes_require_a_single_valid_expression() {
    let volume = r#"<s:listOfGeometryDefinitions><s:analyticGeometry s:id="g1" s:isActive="true">
        <s:listOfAnalyticVolumes><s:analyticVolume s:id="a1" s:functionType="layered" s:domainType="d">
        FORMULA</s:analyticVolume></s:listOfAnalyticVolumes></s:analyticGeometry></s:listOfGeometryDefinitions>"#;
    let math = r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><true/></math>"#;
    for copies in 0..=2 {
        assert_eq!(
            codes(&volume.replace("FORMULA", &math.repeat(copies))).contains(&1221904),
            copies != 1
        );
    }
}
