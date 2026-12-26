//! The stochastic cases of the SBML Test Suite (`sbmlsim-core dsmts`): a few of them on every
//! pull request, so that the statistics of the stochastic simulation stay the expected ones,
//! and the whole Discrete Stochastic Model Test Suite every night.
//!
//! The cases are the ones `scripts/dsmts.py download` unpacks. A test skips without them,
//! and fails without them with `SBMLSIM_CORE_REQUIRE_DSMTS`. The replicates of a seed are the
//! same bits in every run and on every number of threads, so a test passes or fails for good.

use std::path::PathBuf;

use sbmlsim_cli::NativeBackendArg;
use sbmlsim_cli::dsmts::{DsmtsArgs, SUITE_VERSION, Status, report};

/// The directory of the cases, `None` when they are not downloaded.
fn cases() -> Option<PathBuf> {
    let dir = match std::env::var_os("SBMLSIM_DSMTS_PATH") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?
            .join("sbmlsim")
            .join("dsmts")
            .join(SUITE_VERSION),
    };
    if dir.join("SUITE_VERSION").is_file() {
        return Some(dir);
    }
    assert!(
        std::env::var_os("SBMLSIM_CORE_REQUIRE_DSMTS").is_none(),
        "the cases of the DSMTS are not in {}: run `python3 scripts/dsmts.py download`",
        dir.display()
    );
    eprintln!(
        "skipped: the cases of the DSMTS are not in {}",
        dir.display()
    );
    None
}

fn args(cases: PathBuf, only: &str, replicates: usize, reruns: u64) -> DsmtsArgs {
    DsmtsArgs {
        cases,
        replicates,
        seed: 1,
        reruns,
        threads: Some(2),
        only: Some(only.to_string()),
        native_backend: NativeBackendArg::Jit,
        json: None,
        markdown: None,
    }
}

/// The birth and death of 001-01, the immigration and death of 002-01, the events of the
/// time of 002-09 and 002-10, the events of the state of 003-03 and 003-04 and the
/// dimerisation of 003-05: 2000 replicates each, of the one seed 1, without a second run.
#[test]
fn a_few_cases_have_the_expected_means_and_standard_deviations() {
    let Some(cases) = cases() else {
        return;
    };
    let report = report(&args(cases, "1,20,28,29,32,33,34", 2000, 0)).unwrap();
    assert_eq!(report.suite, SUITE_VERSION);
    assert_eq!(report.cases.len(), 7);
    for case in &report.cases {
        assert_eq!(case.status, Status::Pass, "{case:?}");
        assert_eq!(case.method, Some("gillespie"));
        let run = &case.runs[0];
        assert_eq!(run.replicates, 2000);
        assert!(run.points >= 102 && run.firings > 0, "{case:?}");
    }
}

/// A case the engine does not simulate is refused with its diagnostic: the draw of distrib
/// in an event assignment of the case 40.
#[test]
fn a_case_the_engine_does_not_simulate_is_refused() {
    let Some(cases) = cases() else {
        return;
    };
    let report = report(&args(cases, "40", 10, 0)).unwrap();
    assert_eq!(report.cases[0].status, Status::Refused);
    let message = report.cases[0].message.as_deref().unwrap();
    assert!(message.contains("distrib"), "{message}");
    assert!(report.cases[0].runs.is_empty());
}

/// The 39 cases of the Discrete Stochastic Model Test Suite with 10000 replicates, a case
/// which does not pass run again with the next seed: no case fails twice.
#[test]
#[ignore = "slow, the whole DSMTS: its results of 1000000 replicates are in docs/stochastic.md"]
fn the_discrete_stochastic_model_test_suite_passes() {
    let Some(cases) = cases() else {
        return;
    };
    let mut args = args(cases, "1-39", 10_000, 1);
    args.threads = None;
    let report = report(&args).unwrap();
    assert_eq!(report.cases.len(), 39);
    for case in &report.cases {
        assert!(
            matches!(case.status, Status::Pass | Status::PassRerun),
            "{case:?}"
        );
    }
}
