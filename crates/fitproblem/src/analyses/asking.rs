//! The analyses of a document whose simulations a host runs, ask/tell: the analyses of a page.
//!
//! [`AnalysisAsking::ask`] runs the analyses of a request ([`run_analyses`]) on the evaluations
//! the host told ([`Told`], a [`Telling`] per request of the document); where they miss one,
//! the analysis is abandoned and the host is asked for its simulations, and the next ask runs it
//! again from its start with every evaluation told so far, which repeats arithmetic and no
//! simulation. An analysis is a function of its evaluations alone, so its answer is the one of
//! the batch where the host simulates as the engine of the batch does; a host hands in tables,
//! which carry no forward sensitivities, so the jacobian of a Fisher information of a page is
//! the central differences.
//!
//! The replay costs the square of the asks in arithmetic: the profiles of every parameter of
//! the HCTZ document `hctz_pk` (52 points, about 1000 asks) replay 1.5 s natively and about 4 s
//! in a page, next to 2.3 s of the same analyses on the batch (`tests/page_replay.rs`); a
//! finished point of a profile does not depend on a later tell, so a checkpoint per point is
//! what a page of larger profiles would need.

use sbmlsim_abi::{EngineError, HostObservables, HostObserved, SimulationResult};
use sbmlsim_fit::{Ask, Opening, Simulation, Telling};

use super::{
    Analyses, AnalysisAnswer, AnalysisRequest, Miss, Of, ParameterSet, Rows, Source, run_analyses,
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

/// The evaluations of the requests of a document a host told.
#[derive(Debug)]
pub struct Told {
    tellings: Vec<Option<Telling>>,
    openings: Vec<Option<Result<Opening, FitProblemError>>>,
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
        Told {
            tellings: REQUESTS.iter().map(|_| None).collect(),
            openings,
        }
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

    /// The request whose evaluations miss, and what its host is asked for.
    fn ask(&mut self) -> Option<(Of, Ask)> {
        for (at, telling) in self.tellings.iter_mut().enumerate() {
            if let Some(telling) = telling
                && let Some(ask) = telling.ask()
            {
                return Some((REQUESTS[at], ask));
            }
        }
        None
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

    fn sensitivities(&mut self, _: &[f64]) -> Result<Vec<f64>, Miss> {
        Err(Miss::Failed(FitProblemError::unsupported(
            "a host which simulates the conditions hands in tables, which carry no forward \
             sensitivities",
        )))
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
    /// The request whose simulations or observables were asked for last.
    asked: Option<Of>,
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
        })
    }

    /// What the analyses need next, or their answer.
    ///
    /// # Errors
    ///
    /// The errors of the analyses.
    pub fn ask(&mut self) -> Result<AnalysisAsk, FitProblemError> {
        if let Some((of, ask)) = self.told.ask() {
            return Ok(self.asking(of, ask));
        }
        match run_analyses(
            &self.analyses,
            &mut self.told,
            &self.request,
            self.set.as_ref(),
        ) {
            Ok(answer) => Ok(AnalysisAsk::Done(Box::new(answer))),
            Err(Miss::Failed(error)) => Err(error),
            Err(Miss::Pending) => {
                let (of, ask) = self.told.ask().ok_or_else(|| {
                    FitProblemError::analysis("the analyses missed an evaluation they did not ask")
                })?;
                Ok(self.asking(of, ask))
            }
        }
    }

    fn asking(&mut self, of: Of, ask: Ask) -> AnalysisAsk {
        self.asked = Some(of);
        match ask {
            Ask::Simulate(simulations) => AnalysisAsk::Simulate(of, simulations),
            Ask::Observe(question) => AnalysisAsk::Observe(of, question),
            Ask::Done(_) => unreachable!("a telling asks for simulations and observables only"),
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
        let of = self.asked_of()?;
        self.told
            .telling(of)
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
        let of = self.asked_of()?;
        self.told
            .telling(of)
            .map_err(missed)?
            .tell_observed(answer)
            .map_err(|e| FitProblemError::analysis(e.to_string()))
    }

    fn asked_of(&self) -> Result<Of, FitProblemError> {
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
