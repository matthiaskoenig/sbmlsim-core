//! What the planner reads of a description `model/2`: a description of a compiler before the
//! planner is refused, and a unit the description names by the id of its unit definition (a
//! factor which is no prefix) is read with the unit definitions of the description.

mod common;

use common::{Engine, compile, request, sbml, scan, variable};
use sbmlsim_scan::{Scan, ScanErrorKind};

/// The fold model with the parameter `k` in the unit `u37`, 3.7 seconds, which pint has no
/// unit of.
fn fold_in_u37() -> String {
    sbml("scan_fold.xml")
        .replace(
            "<listOfCompartments>",
            r#"<listOfUnitDefinitions>
      <unitDefinition id="u37">
        <listOfUnits>
          <unit kind="second" exponent="1" scale="0" multiplier="3.7"/>
        </listOfUnits>
      </unitDefinition>
    </listOfUnitDefinitions>
    <listOfCompartments>"#,
        )
        .replace(r#"id="k" value="0.2""#, r#"id="k" value="0.2" units="u37""#)
}

/// A scan of the fold model whose pre-initialization sets `k` to `value`.
fn preinit_request(value: &str) -> sbmlsim_scan::ScanRequest {
    let simulation = format!(
        r#"{{"type": "Simulation", "time_unit": null, "start": 0.0, "end": 1.0, "preinit_changes": {{"k": {value}}}, "changes": [], "presimulation": null, "times": null, "steps": 2, "time_shift": 0.0}}"#
    );
    request("failing_point_raise", &scan(&simulation, &[]), &[])
}

#[test]
fn a_description_without_the_time_unit_is_refused() {
    let mut description = compile(&sbml("scan_fold.xml")).description;
    description.time_unit = None;
    description.compiler = "sbmlsim-compiler 0.44.0".to_string();
    let error = Scan::open(preinit_request("0.3"), description).unwrap_err();
    assert_eq!(error.kind, ScanErrorKind::Request);
    assert_eq!(
        error.message,
        "The description of the model 'scan_fold' was written by sbmlsim-compiler 0.44.0, which \
         writes no time unit, initial assignments or time dependence of the model, which a scan \
         plans with: compile the model again with the current sbmlsim-core."
    );
}

#[test]
fn a_quantity_is_converted_into_a_unit_of_a_unit_definition() {
    let model = compile(&fold_in_u37());
    // named `<id>_<hash>` of its expression, as sbmlsim names it in its registry
    assert_eq!(model.description.units["k"], "u37_08f12522");
    assert_eq!(
        model.description.unit_definitions["u37_08f12522"],
        "(3.7*s)"
    );
    let scan = Scan::open(
        preinit_request(r#"{"value": 7.4, "unit": "second"}"#),
        model.description.clone(),
    )
    .unwrap();
    let result = Engine::of(&model).result(scan).unwrap();
    for k in variable(&result, "k") {
        assert!((k - 2.0).abs() < 1e-12, "{k}");
    }
}

/// The fold model with the parameter `k` a temperature in the unit `temperature`, a degree
/// Celsius of the kind `kind`.
fn fold_in_celsius(kind: &str) -> String {
    sbml("scan_fold.xml")
        .replace(
            "<listOfCompartments>",
            &format!(
                r#"<listOfUnitDefinitions>
      <unitDefinition id="temperature">
        <listOfUnits>
          <unit kind="{kind}" exponent="1" scale="0" multiplier="1"/>
        </listOfUnits>
      </unitDefinition>
    </listOfUnitDefinitions>
    <listOfCompartments>"#
            ),
        )
        .replace(
            r#"id="k" value="0.2""#,
            r#"id="k" value="0.2" units="temperature""#,
        )
}

#[test]
fn a_temperature_in_the_kind_celsius_libsbml_writes_converts() {
    // libsbml writes the kind as `Celsius` and reads a kind in any case, so `Celsius` and
    // `celsius` are both the kind celsius: a temperature on the Celsius scale, which a change
    // in kelvin converts into
    for kind in ["Celsius", "celsius"] {
        let model = compile(&fold_in_celsius(kind));
        assert_eq!(model.description.units["k"], "degC", "{kind}");
        let scan = Scan::open(
            preinit_request(r#"{"value": 310.15, "unit": "kelvin"}"#),
            model.description.clone(),
        )
        .unwrap();
        let result = Engine::of(&model).result(scan).unwrap();
        for k in variable(&result, "k") {
            assert!((k - 37.0).abs() < 1e-12, "{kind}: {k}");
        }
    }
}

#[test]
fn shared_model_units_are_local_to_each_scan() {
    use sbmlsim_abi::ModelDescription;
    use sbmlsim_scan::{ModelInfo, Ordered, ScanError, ScanModel};

    struct Loaded(ModelDescription, ModelInfo);

    impl ScanModel for &Loaded {
        fn description(&self) -> &ModelDescription {
            &self.0
        }

        fn model_info(&self) -> Result<ModelInfo, ScanError> {
            Ok(self.1.clone())
        }
    }

    let model = compile(&fold_in_u37());
    let info = ModelInfo::new(&model.description).unwrap();
    let loaded = Loaded(model.description.clone(), info);
    let request = || preinit_request(r#"{"value": 7.4, "unit": "customtime"}"#);
    let plan = |scale: &str| {
        let mut req = request();
        req.units = Ordered(vec![("customtime".into(), scale.into())]);
        Scan::open_from_models(req, Some(&loaded), vec![]).unwrap()
    };
    assert!(std::ptr::eq(
        loaded.1.registry(),
        (&loaded).model_info().unwrap().registry()
    ));
    let first = plan("second");
    let second = plan("2 * second");
    let error = Scan::open_from_models(request(), Some(&loaded), vec![]).unwrap_err();
    assert_eq!(error.kind, ScanErrorKind::Units);
    for (scan, expected) in [(first, 2.0), (second, 4.0)] {
        let result = Engine::of(&model).result(scan).unwrap();
        for k in variable(&result, "k") {
            assert!((k - expected).abs() < 1e-12, "{k}");
        }
    }
}
