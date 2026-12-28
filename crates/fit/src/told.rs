//! The residuals of points of a problem whose simulations a host runs, ask/tell: what an
//! analysis of a page evaluates, which is no optimizer and asks for residuals only.
//!
//! [`Telling::residuals`] answers the residuals of points the host told and notes the others,
//! [`Telling::ask`] asks for the simulations of the noted points (first the simulations of the
//! conditions at the start, against which the definition is resolved), and [`Telling::tell`]
//! takes their tables. The residuals of a point are the ones [`crate::Problem::residuals`]
//! computes from the same tables, through the loss of the problem; every told point is kept, so
//! a caller which runs its arithmetic again from its start after a tell asks for no simulation
//! twice.
//!
//! [`Telling::jacobians`] answers the jacobians of the forward sensitivities of points alike, of
//! a problem whose jacobian is the one of the sensitivities
//! ([`crate::JacobianChoice::Sensitivities`]): the host is asked for the simulations of the
//! conditions with their sensitivities, whose tables carry them, and the jacobian of a point is
//! the one [`crate::Problem::jacobian`] computes from the same tables. A caller which is done
//! with the points it was told drops them ([`Telling::forget`]).

use std::collections::HashMap;

use sbmlsim_abi::{EngineError, HostObservables, HostObserved, SimulationResult};

use crate::ask::Ask;
use crate::problem::{FitError, Opening, Problem, Simulation};

/// A point as a key: the bits of its values.
fn key(x: &[f64]) -> Vec<u64> {
    x.iter().map(|value| value.to_bits()).collect()
}

/// An evaluation whose simulations were told: the values of its varying targets and the outputs
/// of its conditions.
type ToldEvaluation = (Vec<f64>, Vec<Option<Vec<f64>>>);

/// The points whose simulations were told and wait for the answer of the host to their
/// question: the points, the values of their varying targets and the outputs of their
/// conditions, and the question.
struct Observing {
    points: Vec<Vec<f64>>,
    evaluations: Vec<ToldEvaluation>,
    question: HostObservables,
}

/// The residuals of points of a problem told by a host, see the module.
pub struct Telling {
    /// The definition, which the tables of its conditions at the start resolve.
    opening: Option<Box<Opening>>,
    /// The problem, once the definition is resolved.
    problem: Option<Problem>,
    /// The residuals of every told point and whether the integration of a condition of it
    /// failed.
    told: HashMap<Vec<u64>, (Vec<f64>, bool)>,
    /// The points a call of [`Telling::residuals`] missed, each once, in the order of the calls.
    missed: Vec<Vec<f64>>,
    /// The jacobian of every point whose sensitivities were told, `None` where they failed.
    jacobians: HashMap<Vec<u64>, Option<Vec<f64>>>,
    /// The points a call of [`Telling::jacobians`] missed, each once, in the order of the calls.
    missed_jacobians: Vec<Vec<f64>>,
    /// Whether the simulations of the last ask are the ones of the sensitivities of `wanted`,
    /// every condition of every point in their order.
    sensitive: bool,
    /// Why the host has no sensitivities of the problem, once a simulation of them said so.
    refused: Option<String>,
    /// The simulations of the last ask and the values of the varying targets of each of them.
    asked: Vec<Simulation>,
    asked_at: Vec<Vec<u64>>,
    /// The points the simulations of the last ask are for.
    wanted: Vec<Vec<f64>>,
    observing: Option<Observing>,
}

impl std::fmt::Debug for Telling {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Telling")
            .field("told", &self.told.len())
            .field("missed", &self.missed.len())
            .finish_non_exhaustive()
    }
}

impl Telling {
    /// The evaluations of a definition which is still to be resolved, see the module.
    #[must_use]
    pub fn new(opening: Opening) -> Telling {
        Telling {
            opening: Some(Box::new(opening)),
            problem: None,
            told: HashMap::new(),
            missed: Vec::new(),
            jacobians: HashMap::new(),
            missed_jacobians: Vec::new(),
            sensitive: false,
            refused: None,
            asked: Vec::new(),
            asked_at: Vec::new(),
            wanted: Vec::new(),
            observing: None,
        }
    }

    /// The residuals of points, in their order, each with whether the integration of a
    /// condition of it failed (its rows are then [`crate::FAILED_RESIDUAL`]), when the host told
    /// every one of them; `None` otherwise, the points it has not told noted for the next ask,
    /// each once by the bits of its values.
    pub fn residuals(&mut self, points: &[Vec<f64>]) -> Option<Vec<(Vec<f64>, bool)>> {
        let mut found = Vec::with_capacity(points.len());
        for point in points {
            let at = key(point);
            match self.told.get(&at) {
                Some(told) => found.push(told.clone()),
                None => {
                    if !self.missed.iter().any(|missed| key(missed) == at) {
                        self.missed.push(point.clone());
                    }
                }
            }
        }
        (found.len() == points.len()).then_some(found)
    }

    /// The jacobians of the forward sensitivities of the residuals at points, row major, in
    /// their order, `None` for a point whose sensitivities failed (a condition which does not
    /// integrate with them, or derivatives which are not finite where its residuals are),
    /// when the host told every one of them; `None` otherwise, the points it has not told
    /// noted for the next ask, each once by the bits of its values.
    ///
    /// # Errors
    ///
    /// A host whose engine has no sensitivities of a condition of the problem, naming why.
    pub fn jacobians(
        &mut self,
        points: &[Vec<f64>],
    ) -> Result<Option<Vec<Option<Vec<f64>>>>, FitError> {
        if let Some(refused) = &self.refused {
            return Err(FitError::Request(refused.clone()));
        }
        let mut found = Vec::with_capacity(points.len());
        for point in points {
            let at = key(point);
            match self.jacobians.get(&at) {
                Some(told) => found.push(told.clone()),
                None => {
                    if !self.missed_jacobians.iter().any(|missed| key(missed) == at) {
                        self.missed_jacobians.push(point.clone());
                    }
                }
            }
        }
        Ok((found.len() == points.len()).then_some(found))
    }

    /// Drops the residuals and the jacobians of every told point, which a caller which does not
    /// run its arithmetic again from its start (a sampling, after every batch of it) reads no
    /// more; the problem stays resolved.
    pub fn forget(&mut self) {
        self.told.clear();
        self.jacobians.clear();
    }

    /// The problem of the residuals, once the tables of the conditions at the start resolved
    /// its definition.
    #[must_use]
    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_ref()
    }

    /// Whether a call of [`Telling::residuals`] missed points, or an ask waits for its tell.
    #[must_use]
    pub fn missing(&self) -> bool {
        !self.missed.is_empty()
            || !self.missed_jacobians.is_empty()
            || !self.asked.is_empty()
            || self.observing.is_some()
    }

    /// What the host is asked for: the simulations of the conditions at the start, then the
    /// simulations of the points the calls missed, the ones of their residuals before the ones
    /// of their sensitivities, or the observables of the host of the simulations told last;
    /// `None` when nothing is missed.
    #[must_use]
    pub fn ask(&mut self) -> Option<Ask> {
        if let Some(observing) = &self.observing {
            return Some(Ask::Observe(observing.question.clone()));
        }
        if !self.asked.is_empty() {
            return Some(Ask::Simulate(self.asked.clone()));
        }
        if self.missed.is_empty() && self.missed_jacobians.is_empty() {
            return None;
        }
        match (&self.opening, &self.problem) {
            (Some(opening), _) => {
                self.asked = opening.simulations();
                self.asked_at = Vec::new();
                Some(Ask::Simulate(self.asked.clone()))
            }
            (None, None) => None,
            (None, Some(problem)) if self.missed.is_empty() => {
                let wanted = std::mem::take(&mut self.missed_jacobians);
                self.asked = wanted
                    .iter()
                    .flat_map(|point| {
                        let values = problem.values(point);
                        (0..problem.n_conditions())
                            .map(move |condition| problem.sensitive_simulation(condition, &values))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                self.asked_at = Vec::new();
                self.wanted = wanted;
                self.sensitive = true;
                Some(Ask::Simulate(self.asked.clone()))
            }
            (None, Some(problem)) => {
                let wanted = std::mem::take(&mut self.missed);
                let mut seen: HashMap<(usize, Vec<u64>), ()> = HashMap::new();
                let mut asked = Vec::new();
                let mut asked_at = Vec::new();
                for point in &wanted {
                    let values = problem.values(point);
                    let at = key(&values);
                    for condition in 0..problem.n_conditions() {
                        if seen.insert((condition, at.clone()), ()).is_none() {
                            asked.push(problem.simulation(condition, &values));
                            asked_at.push(at.clone());
                        }
                    }
                }
                self.wanted = wanted;
                self.asked = asked;
                self.asked_at = asked_at;
                Some(Ask::Simulate(self.asked.clone()))
            }
        }
    }

    /// Takes the results of the simulations of the last ask, in its order: the table of a
    /// simulation, or the error of the engine which failed it (a failed integration is a point
    /// whose residuals are [`crate::FAILED_RESIDUAL`], as on the batch).
    ///
    /// # Errors
    ///
    /// Results which are not one per simulation of the last ask, a failure of the engine which
    /// is no failed integration, and a table at the start which does not resolve the definition.
    pub fn tell(
        &mut self,
        results: Vec<Result<SimulationResult, EngineError>>,
    ) -> Result<(), FitError> {
        if results.len() != self.asked.len() {
            return Err(FitError::Request(format!(
                "asked for {} simulations and was told {} results",
                self.asked.len(),
                results.len()
            )));
        }
        let asked = std::mem::take(&mut self.asked);
        let asked_at = std::mem::take(&mut self.asked_at);
        if let Some(opening) = self.opening.take() {
            let mut tables = Vec::with_capacity(results.len());
            for (simulation, result) in asked.iter().zip(results) {
                tables.push(match result {
                    Ok(table) => Some(table),
                    // a start which does not integrate is a point of the analysis where the
                    // evaluation fails, see `Opening::resolve_at`
                    Err(EngineError::Integration { .. }) => None,
                    Err(err) => {
                        return Err(FitError::Condition {
                            at: simulation.condition,
                            message: format!(
                                "cannot be simulated at the start of the analysis: {err}"
                            ),
                        });
                    }
                });
            }
            self.problem = Some(opening.resolve_at(&tables)?);
            return Ok(());
        }
        let Some(problem) = &self.problem else {
            return Err(FitError::Request("has no problem to tell".to_string()));
        };
        if std::mem::take(&mut self.sensitive) {
            let points = std::mem::take(&mut self.wanted);
            let mut results = results.into_iter();
            for point in &points {
                let tables: Vec<_> = results.by_ref().take(problem.n_conditions()).collect();
                // an engine without the sensitivities of a condition has none of the problem
                if let Some(Err(EngineError::Unsupported(message))) = tables
                    .iter()
                    .find(|table| matches!(table, Err(EngineError::Unsupported(_))))
                {
                    let refused =
                        format!("a condition carries no forward sensitivities: {message}");
                    self.refused = Some(refused);
                    self.missed_jacobians.clear();
                    return Ok(());
                }
                let jacobian = problem
                    .host_sensitivities(point, tables)?
                    .map(|derivatives| derivatives.jacobian);
                self.jacobians.insert(key(point), jacobian);
            }
            return Ok(());
        }
        let mut outputs: HashMap<(usize, Vec<u64>), Option<Vec<f64>>> = HashMap::new();
        for ((simulation, at), result) in asked.iter().zip(asked_at).zip(results) {
            let output = match result {
                Ok(table) => Some(problem.output_of(simulation.condition, &table)?),
                Err(EngineError::Integration { .. }) => None,
                Err(err) => return Err(FitError::Engine(err)),
            };
            outputs.insert((simulation.condition, at), output);
        }
        let points = std::mem::take(&mut self.wanted);
        let mut evaluations = Vec::with_capacity(points.len());
        for point in &points {
            let values = problem.values(point);
            let k = key(&values);
            let mut of = Vec::with_capacity(problem.n_conditions());
            for condition in 0..problem.n_conditions() {
                of.push(
                    outputs
                        .get(&(condition, k.clone()))
                        .cloned()
                        .ok_or_else(|| {
                            FitError::Request("was not told a simulation it asked for".into())
                        })?,
                );
            }
            evaluations.push((values, of));
        }
        let borrowed: Vec<&[Option<Vec<f64>>]> =
            evaluations.iter().map(|(_, o)| o.as_slice()).collect();
        if let Some(question) = problem.host_question(&borrowed) {
            self.observing = Some(Observing {
                points,
                evaluations,
                question,
            });
            return Ok(());
        }
        self.complete(&points, &evaluations, None);
        Ok(())
    }

    /// Takes the answer of the host to the question of the last ask ([`Ask::Observe`]).
    ///
    /// # Errors
    ///
    /// No question was asked.
    pub fn tell_observed(&mut self, answer: HostObserved) -> Result<(), FitError> {
        let Some(observing) = self.observing.take() else {
            return Err(FitError::Request(
                "asked for no observables of the host: ask() before tell_observed()".to_string(),
            ));
        };
        self.complete(
            &observing.points,
            &observing.evaluations,
            Some((&observing.question, &answer)),
        );
        Ok(())
    }

    /// Keeps the residuals of the told points, through the loss of the problem.
    fn complete(
        &mut self,
        points: &[Vec<f64>],
        evaluations: &[ToldEvaluation],
        answered: Option<(&HostObservables, &HostObserved)>,
    ) {
        let Some(problem) = &self.problem else {
            return;
        };
        for (e, (point, (values, outputs))) in points.iter().zip(evaluations).enumerate() {
            let mut residuals = problem.residuals_of(values, outputs);
            if let Some((question, answer)) = answered {
                problem.write_host(&mut residuals, e, outputs, question, answer);
            }
            problem.finish(values, &mut residuals, outputs);
            let failed = outputs.iter().any(Option::is_none);
            self.told.insert(key(point), (residuals, failed));
        }
    }
}
