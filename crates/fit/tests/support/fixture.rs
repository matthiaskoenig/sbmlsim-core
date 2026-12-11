//! The decay model `y' = -k y` of `crates/host/tests/decay-model`, which the tests of the
//! host, of the pool and of the command line simulate as well, and the fit of its parameter.
//!
//! The data of a fit is what the model itself simulates at a value of `k`, through the same
//! engine and the same request, so the residuals at that value are zero bitwise on a linear
//! scale and a fit which starts somewhere else has to find it again.

#![allow(dead_code)]

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::Duration;

use sbmlsim_abi::{ModelDescription, SimulationRequest};
use sbmlsim_fit::{Curve, Definition, Parameter, Problem, Scale};
use sbmlsim_host::{LoadedModel, Runtime};

/// The value of `k` the data of a fit is simulated at.
pub const K: f64 = 0.3;

pub fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

pub fn model() -> Arc<LoadedModel> {
    let wasm = wat::parse_str(include_str!("../../../host/tests/decay.wat")).unwrap();
    let desc: ModelDescription =
        serde_json::from_str(include_str!("../../../host/tests/decay-model/model.json")).unwrap();
    Arc::new(runtime().load(&wasm, &desc).unwrap())
}

pub fn request() -> SimulationRequest {
    serde_json::from_str(include_str!("../../../host/tests/decay-model/request.json")).unwrap()
}

/// The data of a fit: the time and `y` of the model at `k`, at the times of the request.
pub fn data(k: f64) -> (Vec<f64>, Vec<f64>) {
    let model = model();
    let mut instance = model.instantiate_native().unwrap();
    let prepared = model.prepare(&request(), &["k".to_string()]).unwrap();
    let table = instance.simulate_prepared(&prepared, &[k]).unwrap();
    let columns = table.columns.len();
    let time = table.columns.iter().position(|c| c == "time").unwrap();
    let y = table.columns.iter().position(|c| c == "y").unwrap();
    (
        (0..table.n_rows)
            .map(|row| table.values[row * columns + time])
            .collect(),
        (0..table.n_rows)
            .map(|row| table.values[row * columns + y])
            .collect(),
    )
}

/// The definition of the fit of `k`, starting at `start` on a scale.
pub fn definition(start: f64, scale: Scale) -> Definition {
    let (times, values) = data(K);
    Definition {
        loss: None,
        jacobian: Default::default(),
        priors: Vec::new(),
        prior_correlation: None,
        parameters: vec![Parameter {
            id: "k".to_string(),
            start,
            lower: 0.01,
            upper: 10.0,
            scale,
        }],
        conditions: vec![request().into()],
        curves: vec![Curve {
            condition: 0,
            column: "y".to_string(),
            times,
            values,
            noise: None,
            weight: 1.0,
            negated: false,
            after_change: None,
            likelihood: None,
            reduction: None,
            baseline: false,
            skip: Vec::new(),
            dimension: None,
        }],
    }
}

/// The problem of the fit of `k` on the threads of a pool.
pub fn problem(start: f64, scale: Scale, threads: usize) -> Problem {
    Problem::new(definition(start, scale), model(), threads).unwrap()
}

/// The standard deviation of the measurements of the fit of a pair, which is what a
/// confidence interval of its parameters is measured against: data of this many per cent is
/// what a study of a drug reports.
pub const NOISE: f64 = 0.02;

/// The definition of the fit of `k` and of the initial value of `y`, whose data is the model
/// at `k = K` and `y = 1`, so that a fit of both has to find that pair. Every measurement
/// carries the standard deviation [`NOISE`].
pub fn pair(k: f64, y: f64, scale: Scale) -> Definition {
    let (times, values) = data(K);
    let noise = Some(vec![NOISE; values.len()]);
    Definition {
        loss: None,
        jacobian: Default::default(),
        priors: Vec::new(),
        prior_correlation: None,
        parameters: vec![
            Parameter {
                id: "k".to_string(),
                start: k,
                lower: 0.01,
                upper: 10.0,
                scale,
            },
            Parameter {
                id: "y".to_string(),
                start: y,
                lower: 0.1,
                upper: 10.0,
                scale,
            },
        ],
        conditions: vec![request().into()],
        curves: vec![Curve {
            condition: 0,
            column: "y".to_string(),
            times,
            values,
            noise,
            weight: 1.0,
            negated: false,
            after_change: None,
            likelihood: None,
            reduction: None,
            baseline: false,
            skip: Vec::new(),
            dimension: None,
        }],
    }
}

/// The fit of `k` and `y` against one measurement at the start, which tells `y` and says
/// nothing about `k`: the one case of a parameter the data does not determine.
pub fn one_point(scale: Scale) -> Definition {
    let mut definition = pair(0.5, 2.0, scale);
    definition.curves[0].times = vec![0.0];
    definition.curves[0].values = vec![1.0];
    definition.curves[0].noise = Some(vec![NOISE]);
    definition
}

/// How long a party of a [`Meeting`] waits for the others before the meeting fails. Only
/// chains which do not run next to each other wait this long, so it is no measure of how fast
/// the machine is, only of how long such a failure takes to show.
const PATIENCE: Duration = Duration::from_secs(120);

/// The chains of a piece of work meeting each other while they run, which proves that they
/// run next to each other on the threads of a pool, whatever else the machine runs.
///
/// A chain is work whose steps wait for each other, a run of a start or a side of a profile.
/// Every chain arrives once from the thread it runs on, at its first evaluation, before any
/// work of it fans out over the pool (in the function of the host which derives the values of
/// its condition), and waits there until all of them have arrived. Chains which run next to
/// each other all arrive, however long a busy machine holds a thread of them back, since a
/// thread which waits holds no work of the others. Chains which run one after the other
/// never meet: the first one waits for the others, which do not begin before it ends, until
/// its [`PATIENCE`] is over.
pub struct Meeting {
    parties: usize,
    gathering: Mutex<Gathering>,
    changed: Condvar,
}

#[derive(Default)]
struct Gathering {
    /// Whether the meeting is open, before which nobody arrives: a problem asks the host
    /// while it is made, on the thread of the test.
    open: bool,
    /// The thread and the name of every party which arrived, in the order they did.
    arrived: Vec<(ThreadId, String)>,
    /// Whether every party arrived, after which nobody waits any more.
    met: bool,
    /// Whether a party gave up waiting, after which nobody waits any more either.
    missed: bool,
}

impl Meeting {
    /// A meeting of `parties` chains.
    pub fn new(parties: usize) -> Meeting {
        Meeting {
            parties,
            gathering: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    /// Opens the meeting, which every arrival before passes through.
    pub fn open(&self) {
        self.gathering.lock().unwrap().open = true;
    }

    /// Arrives at the meeting as the party `who` on the thread of the caller, and waits until
    /// every other party has arrived too. A meeting which is not open yet, took place or
    /// failed lets everyone through, so a chain arrives at its first evaluation and passes the
    /// later ones.
    pub fn arrive(&self, who: String) {
        let mut gathering = self.gathering.lock().unwrap();
        if !gathering.open || gathering.met || gathering.missed {
            return;
        }
        gathering.arrived.push((std::thread::current().id(), who));
        if gathering.arrived.len() == self.parties {
            gathering.met = true;
            self.changed.notify_all();
            return;
        }
        let (mut gathering, waited) = self
            .changed
            .wait_timeout_while(gathering, PATIENCE, |gathering| {
                !gathering.met && !gathering.missed
            })
            .unwrap();
        if waited.timed_out() {
            gathering.missed = true;
            self.changed.notify_all();
        }
    }

    /// The parties of the meeting, sorted, once they met on threads of their own; panics
    /// with `what` if they did not.
    pub fn met(&self, what: &str) -> Vec<String> {
        let gathering = self.gathering.lock().unwrap();
        let threads: HashSet<ThreadId> = gathering.arrived.iter().map(|(at, _)| *at).collect();
        let mut parties: Vec<String> = gathering
            .arrived
            .iter()
            .map(|(_, who)| who.clone())
            .collect();
        assert!(
            gathering.met && threads.len() == self.parties,
            "{what} did not run next to each other: {} of {} chains met, on {} threads, in \
             {} s: {parties:?}",
            parties.len(),
            self.parties,
            threads.len(),
            PATIENCE.as_secs()
        );
        parties.sort();
        parties
    }
}
