//! Regression of the 60-day lipid droplet simulation (#215). Run with
//! SBMLSIM_DROPLETS_XML pointing at pkdb_models/tpm/fat/models/output/droplets_liver_fixed.xml
//! from pkdb_models bff57d266.

#[test]
#[ignore = "requires the original pkdb_models SBML file"]
fn droplets_reach_day_sixty() {
    // Nightly CI runs ignored tests but has no access to the private model.
    let Some(path) = std::env::var_os("SBMLSIM_DROPLETS_XML") else {
        eprintln!("Skipping the private model replay. Set SBMLSIM_DROPLETS_XML to run it.");
        return;
    };
    let xml = std::fs::read_to_string(path).unwrap();
    let m = sbmlsim_c::jit(&xml).unwrap();
    for rtol in [1e-8, 1e-6] {
        let settings = sbmlsim_abi::IntegratorSettings {
            relative_tolerance: rtol,
            maximum_num_steps: 10000000,
            absolute_tolerance: sbmlsim_abi::Tolerance::PerState(vec![
                1e-22,
                1e-22,
                1e-22,
                1.5e-22,
                1.0000000000000001e-23,
                1.2000000000000002e-22,
                1.2000000000000002e-22,
                1e-22,
                1e-22,
                1.5e-22,
                1.5e-22,
                1.5e-22,
                1.5e-22,
            ]),
            ..Default::default()
        };
        let mut st = sbmlsim_engine::Stepper::new(
            Box::new(m.model.clone()),
            m.description.clone(),
            settings,
            &[],
            None,
        )
        .unwrap();
        for (name, v) in [
            ("Vext", 3.0906e-13),
            ("Vli_nofat", 7.2114e-13),
            ("[acoa]", 0.1),
            ("[dg]", 0.8),
            ("[ffa]", 0.35),
            ("[ffa_ext]", 0.5),
            ("[ins_ext]", 5e-7),
            ("[tg]", 0.8),
            ("[ffa_ext]", 2.0),
        ] {
            st.set_values(&[(name.into(), v)]).unwrap();
        }
        let initial = st.state().to_vec();
        st.advance(&initial, 0., 86400.).unwrap();
        // Reference integrated with relative tolerance 1e-12.
        assert!(st.state().iter().all(|x| x.is_finite()));
        assert!((st.state()[0] - 86400.).abs() < 1e-6);
        assert!((st.state()[1] - 1.00234934).abs() < 1e-6);
        assert!((st.state()[2] - 1.).abs() < 1e-6);
    }
}
