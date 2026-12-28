//! The analyses of a document whose simulations a host runs, ask/tell: the analyses of a page.
//!
//! [`AnalysisAsking::ask`] runs the analyses of a request ([`run_analyses`]) on the evaluations
//! the host told ([`Told`], a [`Telling`] per request of the document); where they miss one,
//! the analysis is abandoned and the host is asked for its simulations, and the next ask runs it
//! again from its start with every evaluation told so far, which repeats arithmetic and no
//! simulation. An analysis is a function of its evaluations alone, so its answer is the one of
//! the batch where the host simulates as the engine of the batch does. The forward
//! sensitivities of the problem are asked for as simulations with their sensitivities, whose
//! tables carry them ([`Telling::jacobians`]): a point whose sensitivities fail to integrate has
//! none, where the batch takes the differences of its conditions instead.
//!
//! The samples of the posterior are not run again: their sampling ([`Sampling`]) goes on from
//! the batch the host was asked for, after the other analyses of the request, whose answer is
//! kept, and drops the evaluations of every batch it is done with.
//!
//! The replay costs the square of the asks in arithmetic: the profiles of every parameter of
//! the HCTZ document `hctz_pk` (52 points, about 1000 asks) replay 1.5 s natively and about 4 s
//! in a page, next to 2.3 s of the same analyses on the batch (`tests/page_replay.rs`); a
//! finished point of a profile does not depend on a later tell, so a checkpoint per point is
//! what a page of larger profiles would need.

use sbmlsim_abi::{EngineError, HostObservables, HostObserved, SimulationResult};
use sbmlsim_fit::{Ask, JacobianChoice, Opening, Simulation, Telling};

use super::{
    Analyses, AnalysisAnswer, AnalysisRequest, Miss, Of, ParameterSet, Rows, Sampling, Source,
    run_analyses,
};
use crate::FitProblemError;

/// The requests a page evaluates, in the order [`Told`] asks for them.
const REQUESTS: [Of; 5] = [
    Of::Cost,
    Of::Evaluation,
    Of::Predictions,
    Of::Simulated,
    Of::Subjects,
];

/// The request of the cost of a document opened with the jacobian of its forward
/// sensitivities, or why the problem has none (kind `unsupported`).
fn sensitive_opening(analyses: &Analyses) -> Result<Opening, FitProblemError> {
    let mut request = analyses.request(Of::Cost)?.clone();
    request.jacobian = JacobianChoice::Sensitivities;
    let models: Vec<String> = analyses
        .cost()
        .models
        .iter()
        .map(|m| m.id.clone())
        .collect();
    sbmlsim_fit::definition(&request)
        .and_then(|definition| Opening::new(definition, &models))
        .map_err(|e| FitProblemError::unsupported(e.to_string()))
}

/// Why the analyses of a document a host simulates have no jacobian of the forward
/// sensitivities of its problem, `None` for a problem which has it: what
/// [`AnalysisRequest::check_with`] refuses a Fisher information which requires them by.
#[must_use]
pub fn refused_sensitivities(analyses: &Analyses) -> Option<String> {
    sensitive_opening(analyses).err().map(|error| error.message)
}

/// The evaluations of the requests of a document a host told.
#[derive(Debug)]
pub struct Told {
    tellings: Vec<Option<Telling>>,
    openings: Vec<Option<Result<Opening, FitProblemError>>>,
    /// The request of the cost with the jacobian of its forward sensitivities, and why the
    /// problem has none.
    sensitive: Option<Telling>,
    sensitive_opening: Option<Result<Opening, FitProblemError>>,
    refused: Option<FitProblemError>,
    /// Whether the host asked the analyses to stop.
    stop: bool,
}

/// The evaluations a host was asked the simulations of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// The residuals of a request.
    Residuals(Of),
    /// The sensitivities of the request of the cost.
    Sensitivities,
}

impl Asked {
    /// The request whose models simulate the ask.
    fn of(self) -> Of {
        match self {
            Asked::Residuals(of) => of,
            Asked::Sensitivities => Of::Cost,
        }
    }
}

impl Told {
    /// The evaluations of the requests of the analyses of a document, none told yet.
    #[must_use]
    pub fn new(analyses: &Analyses) -> Told {
        let openings = REQUESTS
            .iter()
            .map(|&of| {
                let request = analyses.request(of).ok()?;
                let models = match of {
                    Of::Cost => analyses
                        .cost()
                        .models
                        .iter()
                        .map(|m| m.id.clone())
                        .collect(),
                    _ => analyses
                        .evaluation()
                        .map(|e| e.models.iter().map(|m| m.id.clone()).collect())
                        .unwrap_or_default(),
                };
                let models: Vec<String> = models;
                Some(
                    sbmlsim_fit::definition(request)
                        .and_then(|definition| Opening::new(definition, &models))
                        .map_err(|e| FitProblemError::analysis(e.to_string())),
                )
            })
            .collect();
        let sensitive_opening = Some(sensitive_opening(analyses));
        Told {
            tellings: REQUESTS.iter().map(|_| None).collect(),
            openings,
            sensitive: None,
            sensitive_opening,
            refused: None,
            stop: false,
        }
    }

    /// The evaluations of the sensitivities of the request of the cost.
    fn sensitive(&mut self) -> Result<&mut Telling, Miss> {
        if let Some(refused) = &self.refused {
            return Err(Miss::Failed(refused.clone()));
        }
        if self.sensitive.is_none() {
            let opening = self.sensitive_opening.take().unwrap_or_else(|| {
                Err(FitProblemError::unsupported(
                    "the request of the cost is no request of the document",
                ))
            });
            match opening {
                Ok(opening) => self.sensitive = Some(Telling::new(opening)),
                Err(error) => {
                    self.refused = Some(error.clone());
                    return Err(Miss::Failed(error));
                }
            }
        }
        Ok(self.sensitive.as_mut().expect("made above"))
    }

    /// The jacobians of the sensitivities of points, `None` where they failed.
    fn jacobians(&mut self, points: &[Vec<f64>]) -> Result<Vec<Option<Vec<f64>>>, Miss> {
        self.sensitive()?
            .jacobians(points)
            .map_err(|e| Miss::Failed(FitProblemError::unsupported(e.to_string())))?
            .ok_or(Miss::Pending)
    }

    fn at(of: Of) -> usize {
        REQUESTS.iter().position(|o| *o == of).expect("a request")
    }

    fn telling(&mut self, of: Of) -> Result<&mut Telling, Miss> {
        let at = Told::at(of);
        if self.tellings[at].is_none() {
            let opening = self.openings[at].take().ok_or_else(|| {
                Miss::Failed(FitProblemError::analysis(
                    "the request of the analysis is no request of the document",
                ))
            })??;
            self.tellings[at] = Some(Telling::new(opening));
        }
        Ok(self.tellings[at].as_mut().expect("made above"))
    }

    /// The evaluations which miss, and what their host is asked for.
    fn ask(&mut self) -> Option<(Asked, Ask)> {
        for (at, telling) in self.tellings.iter_mut().enumerate() {
            if let Some(telling) = telling
                && let Some(ask) = telling.ask()
            {
                return Some((Asked::Residuals(REQUESTS[at]), ask));
            }
        }
        let ask = self.sensitive.as_mut()?.ask()?;
        Some((Asked::Sensitivities, ask))
    }

    /// The evaluations a host was asked for.
    fn asked(&mut self, asked: Asked) -> Result<&mut Telling, Miss> {
        match asked {
            Asked::Residuals(of) => self.telling(of),
            Asked::Sensitivities => self.sensitive(),
        }
    }
}

impl Source for Told {
    fn residuals(&mut self, of: Of, points: &[Vec<f64>]) -> Result<Vec<Rows>, Miss> {
        let told = self.telling(of)?.residuals(points).ok_or(Miss::Pending)?;
        Ok(told
            .into_iter()
            .map(|(values, failed)| Rows { values, failed })
            .collect())
    }

    fn sensitivities(&mut self, point: &[f64]) -> Result<Vec<f64>, Miss> {
        self.jacobians(std::slice::from_ref(&point.to_vec()))?
            .remove(0)
            .ok_or_else(|| {
                Miss::Failed(FitProblemError::analysis(
                    "the forward sensitivities of a condition failed to integrate at the point",
                ))
            })
    }

    fn sensitivities_many(&mut self, points: &[Vec<f64>]) -> Result<Vec<Option<Vec<f64>>>, Miss> {
        match self.jacobians(points) {
            Err(Miss::Failed(_)) => Ok(vec![None; points.len()]),
            answered => answered,
        }
    }

    fn stopped(&self) -> bool {
        self.stop
    }

    fn watches_time(&self) -> bool {
        true
    }

    fn forget(&mut self) {
        for telling in self
            .tellings
            .iter_mut()
            .chain([&mut self.sensitive])
            .flatten()
        {
            telling.forget();
        }
    }
}

/// What the analyses of a page ask of their host.
#[derive(Debug)]
pub enum AnalysisAsk {
    /// Simulate these with the models of the request `of` and tell their results.
    Simulate(Of, Vec<Simulation>),
    /// Answer the observables of the host of the simulations told last.
    Observe(Of, HostObservables),
    /// The analyses are done.
    Done(Box<AnalysisAnswer>),
}

/// The analyses of a request of a document driven ask/tell, see the module.
#[derive(Debug)]
pub struct AnalysisAsking {
    analyses: Analyses,
    request: AnalysisRequest,
    set: Option<ParameterSet>,
    told: Told,
    /// The evaluations whose simulations or observables were asked for last.
    asked: Option<Asked>,
    /// The answer of the analyses but the samples of the posterior, once they are done.
    rest: Option<AnalysisAnswer>,
    /// The sampling of the posterior, once the other analyses are done.
    sampling: Option<Sampling>,
}

impl AnalysisAsking {
    /// The analyses of a request, at its parameter set or at `set`.
    ///
    /// # Errors
    ///
    /// What [`AnalysisRequest::check`] refuses, a timeout of the profiles, which a host
    /// without a clock does not give up a scan by, and a document whose groups derive values of
    /// the host ([`sbmlsim_fit::ASK_DERIVE`]), whose analyses run natively.
    pub fn new(
        analyses: Analyses,
        request: AnalysisRequest,
        set: Option<ParameterSet>,
    ) -> Result<AnalysisAsking, FitProblemError> {
        let document = analyses.document();
        if document
            .groups
            .iter()
            .any(|group| group.derived.as_ref().is_some_and(|d| !d.is_empty()))
        {
            return Err(FitProblemError::unsupported(format!(
                "'{}': the analyses of a document which {}",
                document.id,
                sbmlsim_fit::ASK_DERIVE
            )));
        }
        request.check(&analyses)?;
        if request
            .profile
            .as_ref()
            .is_some_and(|p| p.settings.timeout.is_some())
        {
            return Err(FitProblemError::unsupported(format!(
                "'{}': the profiles have a timeout, and the host has no clock to give up a scan \
                 by; give no timeout",
                analyses.document().id
            )));
        }
        let told = Told::new(&analyses);
        Ok(AnalysisAsking {
            analyses,
            request,
            set,
            told,
            asked: None,
            rest: None,
            sampling: None,
        })
    }

    /// What the analyses need next, or their answer.
    ///
    /// # Errors
    ///
    /// The errors of the analyses.
    pub fn ask(&mut self) -> Result<AnalysisAsk, FitProblemError> {
        if let Some((asked, ask)) = self.told.ask() {
            return Ok(self.asking(asked, ask));
        }
        match self.run() {
            Ok(answer) => Ok(AnalysisAsk::Done(Box::new(answer))),
            Err(Miss::Failed(error)) => Err(error),
            Err(Miss::Pending) => {
                let (asked, ask) = self.told.ask().ok_or_else(|| {
                    FitProblemError::analysis("the analyses missed an evaluation they did not ask")
                })?;
                Ok(self.asking(asked, ask))
            }
        }
    }

    /// The analyses on the evaluations told so far: the ones but the samples of the posterior
    /// from their start, until they are done, and then the sampling, on from where it missed
    /// an evaluation.
    fn run(&mut self) -> Result<AnalysisAnswer, Miss> {
        if self.rest.is_none() {
            let mut request = self.request.clone();
            request.sample = None;
            self.rest = Some(run_analyses(
                &self.analyses,
                &mut self.told,
                &request,
                self.set.as_ref(),
            )?);
        }
        let mut answer = self.rest.clone().expect("made above");
        if let Some(options) = &self.request.sample {
            if self.sampling.is_none() {
                let set = self
                    .request
                    .parameter_set
                    .as_ref()
                    .or(self.set.as_ref())
                    .ok_or_else(|| {
                        Miss::Failed(FitProblemError::analysis(
                            "the analyses have no parameter set to analyse",
                        ))
                    })?;
                self.sampling = Some(Sampling::new(&self.analyses, &self.told, set, options)?);
            }
            let sampling = self.sampling.as_mut().expect("made above");
            answer.sample = Some(sampling.advance(&self.analyses, &mut self.told)?);
        }
        Ok(answer)
    }

    /// Stops the sampling of the posterior of the request at its next batch, which ends with
    /// the samples of the iterations it completed; the other analyses run to their end.
    pub fn stop(&mut self) {
        self.told.stop = true;
    }

    /// The iterations and the evaluations of the density of the sampling of the posterior of
    /// the request so far, `None` before it began.
    #[must_use]
    pub fn sampled(&self) -> Option<(usize, usize)> {
        self.sampling
            .as_ref()
            .map(|sampling| (sampling.iterations(), sampling.evaluations()))
    }

    fn asking(&mut self, asked: Asked, ask: Ask) -> AnalysisAsk {
        self.asked = Some(asked);
        let of = asked.of();
        match ask {
            Ask::Simulate(simulations) => AnalysisAsk::Simulate(of, simulations),
            Ask::Observe(question) => AnalysisAsk::Observe(of, question),
            _ => unreachable!("a telling asks for simulations and observables only"),
        }
    }

    /// Takes the results of the simulations of the last ask, in its order.
    ///
    /// # Errors
    ///
    /// No ask before, and the errors of [`Telling::tell`].
    pub fn tell(
        &mut self,
        results: Vec<Result<SimulationResult, EngineError>>,
    ) -> Result<(), FitProblemError> {
        let asked = self.asked_of()?;
        self.told
            .asked(asked)
            .map_err(missed)?
            .tell(results)
            .map_err(|e| FitProblemError::analysis(e.to_string()))
    }

    /// Takes the answer of the host to the question of the last ask.
    ///
    /// # Errors
    ///
    /// No ask before, and the errors of [`Telling::tell_observed`].
    pub fn tell_observed(&mut self, answer: HostObserved) -> Result<(), FitProblemError> {
        let asked = self.asked_of()?;
        self.told
            .asked(asked)
            .map_err(missed)?
            .tell_observed(answer)
            .map_err(|e| FitProblemError::analysis(e.to_string()))
    }

    fn asked_of(&self) -> Result<Asked, FitProblemError> {
        self.asked
            .ok_or_else(|| FitProblemError::analysis("asked for nothing: ask() before tell()"))
    }
}

fn missed(miss: Miss) -> FitProblemError {
    match miss {
        Miss::Failed(error) => error,
        Miss::Pending => FitProblemError::analysis("an evaluation the host has not told"),
    }
}
