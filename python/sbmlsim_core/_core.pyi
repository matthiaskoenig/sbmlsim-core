"""Type stubs of the extension module `sbmlsim_core._core`."""

from collections.abc import Callable, Iterable, Mapping, Sequence
from os import PathLike
from pathlib import Path
from types import ModuleType
from typing import Any, Literal, SupportsFloat, TypedDict, overload

import numpy
import numpy.typing

sbml: ModuleType

COLOR_SCALES: list[str]
"""The names of the colour scales of the figures, every map followed by its reversal `<name>_r`.

Since 0.30.0: the sequential and the diverging colour maps of matplotlib in lower case.
"""
FIGURE_CONTRACT: str
FIT_CONTRACT: str
FIT_CONVERGED: list[str]

class FitMethod(TypedDict):
    """An optimizer of a fit, an entry of `FIT_METHODS`."""

    kind: str
    settings: list[str]
    options: list[str]
    uses_start: bool
    finite_bounds: bool

FIT_METHODS: dict[str, FitMethod]
"""The statuses of a run of a fit which converged, scipy's `success`."""
FIT_FAILED_RUN: str
"""The status of a run of a fit which failed with an error of its own, its `message` the error."""
FIT_PLOTS: list[str]
"""The plots of a fit of `fitplot`, `waterfall`, `traces`, `goodness_of_fit`, ..."""
MODEL_CONTRACT: str
PLAN_CONTRACT: str
FITPROBLEM_CONTRACT: str
"""The contract of the plans of a scan, `plan/1` (since 0.45.0)."""
SCAN_CONTRACT: str
"""The contract of the request of a scan, `scan/1` (since 0.45.0)."""
SCAN_RESULT_CONTRACT: str
"""The contract of the result of a scan, `scanresult/1` (since 0.45.0)."""
REFERENCES_CONTRACT: str
"""The contract of the request of the references of a design, `references/1` (since 0.46.0)."""
REPLAY_RATE_RULES: bool
SIMULATION_CONTRACT: str
THIRD_PARTY: str
__version__: str
__allocator__: str

class SbmlsimCoreError(Exception):
    """The base class of every error of sbmlsim_core."""

class CompileError(SbmlsimCoreError):
    """An SBML model which cannot be compiled."""

class LoadError(SbmlsimCoreError):
    """A model or a runtime which cannot be loaded, or an instance which cannot be made."""

class CompiledModel:
    """Native model code and its description, with an explicit browser export."""

    @property
    def wasm_description(self) -> dict[str, Any]:
        """Description of the explicit browser export."""
    @property
    def wasm(self) -> bytes:
        """The module `model.wasm`."""

    @property
    def description(self) -> dict[str, Any]:
        """The description of the model, `model.json` of `model/2`, as a dict."""

class SimulationError(SbmlsimCoreError):
    """The base class of the errors of a simulation."""

class RequestError(SimulationError):
    """A request which the engine refuses."""

class IntegrationError(SimulationError):
    """An integration which failed."""

    flag: int
    time: float

class UnsupportedError(SimulationError):
    """A simulation the engine does not support."""

class InternalError(SimulationError):
    """A failure of the engine itself."""

class UnitError(SbmlsimCoreError):
    """An expression which is no unit, or units which do not convert (since 0.45.0).

    A unit with an offset, two units of other dimensions or a unit defined again with
    another value.
    """

class ScanError(SbmlsimCoreError):
    """A scan which cannot be planned or which failed (since 0.45.0)."""

    kind: str
    """`request`, `units`, `unsupported` or `point`."""
    point: int | None
    """The flat index of the failed point of an error of the kind `point`, else none."""

class FitProblemError(SbmlsimCoreError):
    """A document `fitproblem/1` which cannot be planned into requests `fit/1` (since 0.48.0)."""

    kind: str
    """`document`, `model`, `gap` or `unsupported`."""
    gaps: list[tuple[str, str]]
    """The `(code, message)` of every gap of the kind `gap`, else empty."""

class FitModel:
    """The model of a fit: a model of a document with the observables of its requests."""

    @property
    def id(self) -> str:
        """The id of the model in the document."""
    @property
    def constants(self) -> dict[str, float]:
        """The constant helper parameters the model of the fit adds, id to value."""
    @property
    def rules(self) -> list[str]:
        """The helper parameters of an assignment rule the model of the fit adds."""
    @property
    def observables(self) -> list[str]:
        """The observables of an assignment rule the model of the fit adds."""
    def load(self, runtime: Runtime, *, parameter_jacobian: bool = True) -> LoadedModel:
        """Compile and load the edited fit model with the selected runtime."""

    def compile(self, *, parameter_jacobian: bool = True) -> CompiledModel:
        """Compiles the model of the fit, without `model_jac_p` unless `parameter_jacobian`."""

def fitproblem_analyses(
    document: str,
    models: Mapping[
        str, str | tuple[str, CompiledModel | LoadedModel | Mapping[str, Any]]
    ],
    cost: Mapping[str, LoadedModel],
    evaluation: Mapping[str, LoadedModel] | None,
    request: str,
    *,
    fitted: Sequence[float] | None = None,
    check: bool = False,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
) -> str:
    """The analyses of the JSON text of a document at a parameter set, on the batch of the engine.

    `request` is the JSON text of the request of the analyses, `cost` and `evaluation` the loaded
    models of the fit of the request of the cost and of the evaluation; `fitted`, the values of
    the parameters of a fit in the units of the model, is the parameter set `fit` of a request
    which gives none. With `check` nothing runs and what the analyses refuse is refused. Returns
    the JSON text of the answer, empty for a check.
    """

def fitproblem_build(
    document: str,
    models: Mapping[
        str, str | tuple[str, CompiledModel | LoadedModel | Mapping[str, Any]]
    ],
    fit: str | None = None,
    seed: int | None = None,
) -> dict[str, Any]:
    """The requests `fit/1` of the cost and of the evaluation of the JSON text of a document.

    A number of a request which is not finite is the text JSON writes it as. `fit`, the JSON
    text of the options of a fit of the document, gives the request of the cost its optimizer
    and its starts; `seed` is the seed of the draws of distrib of the models, whose ids by the
    model are `draws`.
    """

def fitproblem_check_options(options: str) -> None:
    """Checks the JSON text of the options of a fit without a document."""

def fitproblem_starts(
    document: str, size: int, sampling: str, seed: int, min_bound: float
) -> list[list[float]]:
    """The start values of `size` runs of the JSON text of a document, one row per run."""

def fitproblem_document_problem(
    document: str,
    models: Mapping[
        str, str | tuple[str, CompiledModel | LoadedModel | Mapping[str, Any]]
    ],
    cost: Mapping[str, LoadedModel],
    evaluation: Mapping[str, LoadedModel] | None,
    *,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
) -> DocumentProblem:
    """The problem of the JSON text of a document on the batch of the engine (since 0.48.0).

    `draw_seed` is the seed of the draws of distrib of the models, which a document of models
    with draws needs.
    """

class DocumentProblem:
    """The problem of a document on the batch of the engine, built once (since 0.48.0)."""

    @property
    def parameters(self) -> list[str]:
        """The ids of the parameters, in the order of a point."""
    @property
    def n_residuals(self) -> int:
        """The length of the residual vector."""
    @property
    def prior_rows(self) -> int:
        """The number of the rows of the priors, the last ones of the residual vector."""
    @property
    def offset(self) -> float:
        """The constant of the cost."""
    @property
    def refused_jacobian(self) -> str | None:
        """Why the problem has no jacobian of the forward sensitivities."""
    def residuals(
        self, x: Sequence[float]
    ) -> tuple[numpy.typing.NDArray[numpy.float64], bool]:
        """The residual vector at a point and whether its evaluation failed."""
    def residuals_many(
        self, xs: Sequence[Sequence[float]]
    ) -> list[tuple[numpy.typing.NDArray[numpy.float64], bool]]:
        """The residual vectors of points, one batch of the engine."""
    def cost(self, x: Sequence[float]) -> float:
        """The cost at a point, infinite for a failed evaluation."""
    def cost_many(self, xs: Sequence[Sequence[float]]) -> list[float]:
        """The costs of points, one batch of the engine."""
    def data_residuals(
        self, x: Sequence[float]
    ) -> tuple[numpy.typing.NDArray[numpy.float64], float, int, bool]:
        """The residuals of the data, their cost, the data points and the failure."""
    def jacobian(
        self, x: Sequence[float], *, step: float | None = None, of: str = "auto"
    ) -> dict[str, Any]:
        """The jacobian of the residuals of the data, `{"values", "jacobian_of", "step"}`."""
    def optimizer_jacobian(
        self, x: Sequence[float]
    ) -> numpy.typing.NDArray[numpy.float64]:
        """The jacobian an optimizer steps with, `(n_residuals, parameters)`."""
    def evaluate(self, x: Sequence[float]) -> list[dict[str, Any]]:
        """The evaluation of every evaluated mapping at a point."""
    def curves(self, x: Sequence[float]) -> list[dict[str, Any]]:
        """The curve of a report of every evaluated mapping at a point."""
    def predictions(
        self, x: Sequence[float], indices: Sequence[int]
    ) -> tuple[list[list[float]], bool]:
        """The predictions of the mappings `indices` at a point and whether they failed."""
    def draw_predictions(
        self, draws: Sequence[Sequence[float]]
    ) -> tuple[Any, list[bool]]:
        """IPRED by draw in parameter units with the failure flags."""
    def subject_predictions(
        self,
        subjects: Sequence[tuple[Sequence[float], Sequence[float]]],
        targets: Sequence[str],
        *,
        indices: Sequence[int] | None = None,
    ) -> list[tuple[list[list[float]], bool]]:
        """The predictions of subjects per mapping and whether their simulations failed."""
    @property
    def subject_problems(self) -> int:
        """The number of the sets of targets and mappings whose subjects were prepared."""
    def analyses(self, request: str, *, fitted: Sequence[float] | None = None) -> str:
        """The JSON text of the analyses of the JSON text of a request."""
    def fit(
        self,
        options: str,
        *,
        on_run: Callable[[int, dict[str, Any]], None] | None = None,
        identifiability: str | None = None,
    ) -> dict[str, Any]:
        """The fit of the JSON text of the options of a fit."""

def fitproblem_plans(
    document: str,
    models: Mapping[
        str, str | tuple[str, CompiledModel | LoadedModel | Mapping[str, Any]]
    ],
) -> str:
    """The JSON text of the plan every group of the JSON text of a document simulates."""

class EquilibrationBatch:
    """Pre-dose parent states for the scans of one experiment."""

class ScanPlanner:
    """The planner of a scan against a loaded model, which `sbmlsim_core.scan` wraps."""

    def __init__(
        self,
        request: str,
        model: LoadedModel | None = None,
        models: dict[str, LoadedModel] | None = None,
        *,
        retain_from: tuple[float, str] | None = None,
    ) -> None:
        """Plans the scan of the JSON text of a request `scan/1` against its models."""

    def ask(self) -> tuple[str, Any]:
        """The next round: `("simulate", list)`, `("observe", dict)` or `("done", None)`."""

    @property
    def round_model(self) -> str | None:
        """The key of the model of the last round of simulations, `None` for the run's."""

    def finished_models(self) -> list[str]:
        """The keys of the models of a dimension of models whose points have all run."""

    def tell(self, results: Iterable[SimulationOutput | PointError]) -> None:
        """Takes the answers of a round of simulations, in the order of its requests."""

    def tell_observed(self, values: Mapping[str, Any]) -> None:
        """Takes the values of a round of the observables of the host."""

    def advance(
        self,
        executor: BatchExecutor | None,
        on_batch: Callable[[int, int], object] | None = None,
        executors: Mapping[str, BatchExecutor] | None = None,
        observe: bool = True,
        parents: EquilibrationBatch | None = None,
    ) -> tuple[str, Any]:
        """Runs the rounds on the executors until another round, a model without one or the end.

        With `observe` false a round of the observables of the host raises `ScanError`.
        """

    @property
    def progress(self) -> tuple[int, int]:
        """The points of the block which ran and the points of the block."""

    def result(self) -> dict[str, Any]:
        """The result `scanresult/1` of a scan which is done, once."""

class PointError:
    """A point of a batch which failed: the error of its simulation as a value."""

    @property
    def kind(self) -> str:
        """The kind: `request`, `integration`, `unsupported` or `internal`."""

    @property
    def message(self) -> str:
        """The message of the error."""

    @property
    def flag(self) -> int | None:
        """The return flag of CVODE of an integration which failed, else none."""

    @property
    def time(self) -> float | None:
        """The time an integration which failed reached, else none."""

class SimulationOutput:
    """The table of a simulation."""

    @property
    def columns(self) -> list[str]:
        """The names of the columns, `time` first."""

    @property
    def values(self) -> numpy.typing.NDArray[numpy.float64]:
        """The values, of the shape `(n_rows, len(columns))`, in C order."""

    @property
    def sensitivities(self) -> OutputSensitivities | None:
        """The forward sensitivities, `None` for a request which did not ask for them."""

    @property
    def local_errors(self) -> OutputLocalErrors | None:
        """The local error estimates, `None` for a request which did not ask for them."""

    @property
    def root_guard(self) -> dict[str, Any] | None:
        """The state of the guard of the roots at the end, `None` for a request without `root_guard`."""

class OutputSensitivities:
    """The forward sensitivities of the columns of a table."""

    @property
    def parameters(self) -> list[str]:
        """The ids of the parameters, the `sensitivities` of the request, in their order."""

    @property
    def values(self) -> numpy.typing.NDArray[numpy.float64]:
        """The derivatives, of the shape `(n_rows, len(columns), len(parameters))`, in C order."""

class OutputLocalErrors:
    """The local error estimates of the integrator at the rows of a table."""

    @property
    def states(self) -> list[str]:
        """The ids of the states, in the order of the state vector of the model."""

    @property
    def errors(self) -> numpy.typing.NDArray[numpy.float64]:
        """The estimates of the last step before every row, of the shape `(n_rows, len(states))`."""

    @property
    def weights(self) -> numpy.typing.NDArray[numpy.float64]:
        """The weights of the error test of that step, of the same shape."""

class PreparedSimulation:
    """A validated request bound to one loaded model, reusable across its instances."""

    @property
    def n_values(self) -> int:
        """Number of ordered numeric inputs required for each point."""

class Instance:
    """A model in an engine of its own; simulates one request after the other."""

    def simulate(self, request: dict[str, Any]) -> SimulationOutput:
        """Simulates a request of `simulation/1` and gives its table."""

    def simulate_prepared(
        self,
        prepared: PreparedSimulation,
        values: Sequence[float] = ...,
        *,
        point: int = 0,
    ) -> SimulationOutput:
        """Runs a prepared request with the ordered input values.

        `point` is the point of a batch (since 0.107.0): its draws of distrib, its order
        of simultaneous events and the firings of a stochastic simulation come from the
        child seed `point` of the seed of the request, the seed itself for the point 0.
        """

    def stats(self) -> dict[str, int | float]:
        """The statistics of the integrator of the last simulation.

        The counts as integers, the times and steps of its state as floats.
        """

class AdvanceResult:
    """What an advance of a `Stepper` answers (since 0.49.0)."""

    @property
    def state(self) -> numpy.typing.NDArray[numpy.float64]:
        """The state at the end of the advance, in the order of `Stepper.state_ids`."""

    @property
    def time(self) -> float:
        """The end of the advance, the time of its state."""

    @property
    def steps(self) -> int:
        """The steps the integrator took."""

    @property
    def rejected(self) -> int:
        """The attempts of a step the integrator rejected."""

class Stepper:
    """A model advanced from a given state one interval at a time (since 0.49.0).

    Made by `LoadedModel.stepper`: an instance of its own, which advances without the GIL,
    so steppers advance on several threads with the bits of one thread.
    """

    @property
    def state(self) -> numpy.typing.NDArray[numpy.float64]:
        """The state, a new array in the order of `state_ids`."""

    @property
    def state_ids(self) -> list[str]:
        """The selection of every value of the state.

        `[S]` of a species which stores its concentration, else the id.
        """

    @property
    def time(self) -> float:
        """The time of the state."""

    @property
    def parameters(self) -> numpy.typing.NDArray[numpy.float64]:
        """The parameters, a new array in the order of `parameter_ids`."""

    @property
    def parameter_ids(self) -> list[str]:
        """The ids of the parameters of the model."""

    @property
    def memory_bytes(self) -> int:
        """An estimate of the memory of the stepper in bytes."""

    def advance(
        self,
        t1: float,
        *,
        state: numpy.typing.ArrayLike | None = None,
        t0: float | None = None,
    ) -> AdvanceResult:
        """Integrates from `state` at `t0` to `t1`.

        The state and the time of the stepper without them.
        """

    def set_state(
        self, state: numpy.typing.ArrayLike, time: float | None = None
    ) -> None:
        """Sets the state and its time, the time of the stepper without one."""

    def set_parameters(
        self, values: Mapping[str, float] | Sequence[tuple[str, float]]
    ) -> None:
        """Sets parameters by their id for the advances after it."""

    def set_values(
        self, values: Mapping[str, float] | Sequence[tuple[str, float]]
    ) -> None:
        """Sets values by selection (`S`, `[S]`, an entity), one after the other."""

    def values(self, selections: Sequence[str]) -> numpy.typing.NDArray[numpy.float64]:
        """The values of the selections at the time and the state of the stepper.

        The selections of a simulation, the rates of change `X'` and the elasticities
        `uec(R, S)`.
        """

    def copy(self) -> Stepper:
        """A copy by its state, which advances with the bits of this one."""

class LoadedModel:
    """A model compiled for an engine, which makes the instances that simulate it."""

    @property
    def backend(self) -> Literal["native-jit", "native-c", "native-tiered"]:
        """The backend of the runtime which loaded this model."""

    @property
    def native_code(self) -> Literal["jit", "c"] | None:
        """The code which runs the functions of the model now."""

    @property
    def native_fallback(self) -> str | None:
        """Why a model of "native-jit" or "native-tiered" runs the code of the C target."""

    def wait_for_native_c(self) -> None:
        """Wait until the library of the C target of a "native-tiered" model is taken.

        Raises LoadError with the error of its compilation, after which the model keeps the
        JIT; returns at once for a model of another backend.
        """

    @property
    def native_c_provenance(self) -> dict[str, Any] | None:
        """Compiler, flags, source and library hashes of the code of the C target, or None."""

    @property
    def description(self) -> dict[str, Any]:
        """The description of the model, `model/2`, as a dict."""

    def initial_values(self) -> dict[str, float]:
        """The values of the selections of the model as loaded."""

    def instance(self) -> Instance:
        """A new instance of the model."""

    def stepper(
        self,
        settings: Mapping[str, Any] | None = None,
        changes: Mapping[str, float] | Sequence[tuple[str, float]] | None = None,
        *,
        seed: int | None = None,
    ) -> Stepper:
        """A stepper of the model, initialized with `changes` (since 0.49.0).

        `seed` draws the draws of distrib of the model; a model with draws needs one.
        """

    def prepare(
        self, request: dict[str, Any], *, varying: Sequence[str] = ...
    ) -> PreparedSimulation:
        """Validates the request and ordered varying input IDs once."""

    def fit(
        self,
        request: dict[str, Any],
        *,
        threads: int | None = None,
        on_run: Callable[[int, dict[str, Any]], None] | None = None,
        observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
        derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    ) -> dict[str, Any]:
        """Fits the parameters of the model to data with a request of the contract `fit/1`.

        `observe(question)` answers the observables of the host of a request whose curves
        read them (the reduction `host`), see `fit_problem_of_models`; such a request
        without it raises `ValueError` before the fit runs; `derive(question)` derives the
        targets of the host of its conditions (since 0.48.0).
        """

    def fit_problem(
        self,
        request: dict[str, Any],
        *,
        threads: int | None = None,
        observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
        derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    ) -> FitProblem:
        """The problem of a fit of `fit/1`, for an optimizer which stays in python.

        `observe(question)` answers the observables of the host of a request whose curves
        read them (the reduction `host`), see `fit_problem_of_models`.
        """

    def batch_executor(self, *, threads: int | None = None) -> BatchExecutor:
        """Creates a reusable pool with lazy workers and retained instances."""

    def simulate_many(
        self,
        requests: Sequence[dict[str, Any]],
        *,
        threads: int | None = None,
    ) -> list[SimulationOutput | PointError]:
        """Simulates every request on `threads` threads, in the order of the requests."""

class FitEvaluation(TypedDict):
    """The evaluation of a point of a `FitProblem`, `FitProblem.evaluate` (since 0.77.0)."""

    residuals: numpy.typing.NDArray[numpy.float64]
    """The residuals of the point, as `FitProblem.residuals`."""
    jacobian: numpy.typing.NDArray[numpy.float64] | None
    """The jacobian of the point, as `FitProblem.jacobian`; `None` unless asked for."""
    failed: bool
    """Whether the integration of a condition of the point failed."""
    fallbacks: int
    """The conditions whose forward sensitivities failed where their simulation did not.

    Their rows of the jacobian are central differences instead; 0 without `jacobian` and for
    a jacobian of the differences (since 0.81.0).
    """

class FitProblem:
    """The objective of a fit of the engine: the residuals and the jacobian of a point."""

    @property
    def parameters(self) -> list[str]:
        """The ids of the parameters an optimizer searches, in the order of the point."""

    @property
    def n_residuals(self) -> int:
        """The number of residuals of one evaluation."""

    @property
    def threads(self) -> int:
        """The threads of the batch of an evaluation."""

    @property
    def start(self) -> list[float]:
        """The start of the fit, in the space an optimizer searches."""

    @property
    def bounds(self) -> tuple[list[float], list[float]]:
        """The bounds of the parameters in that space."""

    @property
    def scales(self) -> list[Literal["lin", "log", "log10"]]:
        """The scale an optimizer searches every parameter on, in the order of the point.

        `values` maps a point of that space to the linear scale; the columns of `jacobian`
        are the derivatives in the point of that space (since 0.77.0).
        """

    @property
    def jacobian_of(self) -> str:
        """Where the jacobian comes from: `sensitivities`, `difference_quotient`, `central_differences` or `refused`.

        `refused` is a problem without a jacobian of the engine (`refused_jacobian`).
        """

    @property
    def refused_jacobian(self) -> str | None:
        """Why the problem has no jacobian of the engine, `None` for one which has one."""

    @property
    def simulations(self) -> int:
        """The simulations the problem has run since it was built."""

    @property
    def sensitivity_fallbacks(self) -> int:
        """The conditions whose forward sensitivities fell back to central differences.

        Counted over every jacobian of the sensitivities since the problem was built, once per
        jacobian: their sensitivities failed to integrate where their simulation did not
        (since 0.81.0).
        """

    @property
    def inner_parameters(self) -> list[str]:
        """The ids of the inner parameters of a hierarchical fit, in the order of `inner_values`.

        Empty for the problem of a fit of every parameter (since 0.83.0).
        """

    def values(self, x: Sequence[float]) -> list[float]:
        """The values of the parameters at a point, on the linear scale."""

    def inner_values(self, x: Sequence[float]) -> list[float]:
        """The inner parameters of a hierarchical fit at their optimum at a point (since 0.83.0).

        On the linear scale, in the order of `inner_parameters`: the optimum the residuals of
        the point are profiled over. The ones of an evaluation of the point, which the problem
        remembers, else out of one more batch of the engine. Raises `ValueError` for the
        problem of a fit of every parameter and at a point where a condition of an inner
        measurement fails to integrate.
        """

    def step(self, at: int, x: Sequence[float]) -> float:
        """The relative step the jacobian of that parameter takes at a point."""

    def residuals(self, x: Sequence[float]) -> numpy.typing.NDArray[numpy.float64]:
        """The residuals at a point, one batch of the engine."""

    def cost(self, x: Sequence[float]) -> float:
        """Half the sum of the squares of those residuals."""

    def jacobian(self, x: Sequence[float]) -> numpy.typing.NDArray[numpy.float64]:
        """The jacobian at a point, `(n_residuals, parameters)`, one batch of the engine."""

    def evaluate(self, x: Sequence[float], *, jacobian: bool = False) -> FitEvaluation:
        """The residuals, the jacobian with `jacobian` and the failure at a point.

        One batch of the engine: the simulations of the jacobian give the residuals of the
        point as well. `failed` says whether the integration of a condition failed, whose
        residuals are then `FAILED_RESIDUAL` (since 0.77.0).
        """

    def optimizer_jacobian(
        self, x: Sequence[float]
    ) -> numpy.typing.NDArray[numpy.float64]:
        """The jacobian an optimizer steps with, `(n_residuals, parameters)`.

        `jacobian`, and the difference quotients of the residuals of a problem which refuses it.
        """
    def evaluate_many(self, points: Sequence[Sequence[float]]) -> dict[str, Any]:
        """The residuals at many points as one batch of the engine (0.78.0).

        The simulations of every point run next to each other on the threads of the
        problem, the GIL released. A dict of the `residuals`, `(points, n_residuals)`, and
        whether the integration of a condition of a point `failed`, `(points,)`.
        """
    def optimize(
        self,
        starts: Sequence[Sequence[float]],
        settings: Mapping[str, Any] | None = None,
    ) -> list[dict[str, Any]]:
        """Runs the optimizer of the engine from every start, next to each other (0.78.0).

        The starts are points of the search space; they share the threads of the problem
        with the simulations of their evaluations, the GIL released. `settings` is the
        `optimizer` of a request of `fit/1`. One dict per start: `x`, `cost`, `start_cost`,
        `status`, `polish_status`, `iterations`, `evaluations`, `jacobians`, `seconds` and
        `trace` (the cost at the start and after every iteration), or `error` for a run which
        failed.
        """

def petab_manifest(text: str) -> dict[str, Any]: ...
def petab_rows(file: str, text: str) -> list[dict[str, str]]: ...
def petab_render(
    config: Mapping[str, Any], tables: Mapping[str, list[dict[str, str]]]
) -> tuple[str, dict[str, str]]: ...
def petab_formula_mathml(formula: str) -> str: ...

class PetabProblem:
    """A PEtab v2 problem read, compiled and evaluated in Rust (since 0.38.0).

    The class of `sbmlsim_core.petab.Problem`.
    """

    @property
    def model_provenance(self) -> dict[str, dict[str, Any]]:
        """Report the backend, the code and the C provenance of every edited model."""

    @staticmethod
    def from_yaml(
        yaml: str | PathLike[str],
        *,
        relative_tolerance: float | None = None,
        absolute_tolerance: float | None = None,
        data_at_change: str | None = None,
        extension: str = "read",
        runtime: Runtime | None = None,
        parameter_jacobian: bool = False,
        seed: int | None = None,
    ) -> PetabProblem:
        """Reads a problem from its YAML file, with the files it names next to it.

        `runtime` is the runtime its models are loaded into (since 0.54.1), whose deadline and
        memory bound apply to its simulations; a runtime of the default deadline without.
        `parameter_jacobian` compiles the models with the analytic parameter Jacobian, which
        the sensitivities of `fit_problem(jacobian="sensitivities")` integrate (since 0.77.0).
        `seed` is the seed of the draws of distrib of the models: every simulation of the plan
        draws from the child seed of its index, at every evaluation the same.
        """

    @staticmethod
    def from_files(
        files: Mapping[str, bytes],
        yaml: str,
        *,
        relative_tolerance: float | None = None,
        absolute_tolerance: float | None = None,
        data_at_change: str | None = None,
        extension: str = "read",
        runtime: Runtime | None = None,
        parameter_jacobian: bool = False,
        seed: int | None = None,
    ) -> PetabProblem:
        """Reads a problem from the contents of its files, by their names."""

    @property
    def networks(self) -> list[dict[str, Any]]:
        """Bound SciML networks. Empty for an ordinary PEtab problem."""

    def network_arrays(self, x: Sequence[float] | None = None) -> bytes:
        """A PEtab SciML HDF5 file of the network weights at a point."""

    @property
    def parameters(self) -> list[str]:
        """The ids of the estimated parameters, in the order of a point."""

    @property
    def nominal(self) -> list[float]:
        """The nominal values of the estimated parameters."""

    @property
    def bounds(self) -> tuple[list[float], list[float]]:
        """The bounds of the estimated parameters."""

    @property
    def simulation_metadata(self) -> dict[str, tuple[str, ...] | tuple[float, ...]]:
        """The immutable columns shared by every simulation table, in row order."""

    @property
    def n_measurements(self) -> int:
        """The number of measurements."""

    @property
    def n_simulations(self) -> int:
        """The number of simulations of an evaluation."""

    @property
    def cost_offset(self) -> float:
        """What the cost of `fit_problem` carries on top of the objective of PEtab."""

    def requests(self, x: Sequence[float] | None = None) -> list[dict[str, Any]]:
        """The requests of `simulation/1` of every simulation at a point."""

    def evaluate(
        self,
        x: Sequence[float] | None = None,
        *,
        simulation_table: bool = True,
        sensitivities: bool = False,
    ) -> dict[str, Any]:
        """The log-likelihood, chi2, the log priors and the simulations at a point.

        With `sensitivities` (since 0.78.0) the simulations integrate their forward
        sensitivities, and `simulated_sensitivities` holds the derivatives of `simulated` in
        the estimated parameters on their linear scale, one row per measurement, `NaN` in the
        rows of a simulation which failed or refused them (algebraic rules, delays). A
        simulation whose sensitivities fail to integrate, or are not finite, where its
        simulation succeeds takes the central differences of its simulated values instead, as
        the jacobian of a fit does, and `fallbacks` (since 0.81.0) counts those simulations.
        """

    def llh(self, x: Sequence[float] | None = None) -> float:
        """The log-likelihood of PEtab at a point, the nominal values without."""

    def fit_problem(
        self,
        *,
        threads: int | None = None,
        jacobian: Literal[
            "auto", "sensitivities", "difference_quotient", "central_differences"
        ] = "auto",
        hierarchical: bool = False,
    ) -> FitProblem:
        """The problem of the fit of the engine, for an optimizer of python.

        `jacobian` is where its jacobian comes from (since 0.77.0): `auto`, what is fastest,
        `sensitivities`, the forward sensitivities, `difference_quotient`, the forward
        differences, or `central_differences`, the central differences, for a model whose
        experiments carry no sensitivities (algebraic rules, delays). `hierarchical` gives
        the problem of the hierarchical fit, whose parameters are the estimated ones which
        are no inner parameter (see `fit`).
        """

    def fit(
        self,
        settings: Mapping[str, Any] | None = None,
        *,
        starts: int | Sequence[Sequence[float]] | None = None,
        seed: int = 0,
        sampling: Literal["uniform", "prior"] = "uniform",
        threads: int | None = None,
        hierarchical: bool = False,
    ) -> dict[str, Any]:
        """Fits the estimated parameters in the engine, from the nominal values or several starts.

        A tolerance of the optimizer which `settings` does not give (`gradient_tolerance`,
        `step_tolerance`, `cost_tolerance`) is the relative tolerance of the integrator,
        at least 1e-8. `starts` (since 0.81.0) is the points the fits start from or their
        number: the nominal values and `starts - 1` points of `draw_starts(starts - 1,
        seed=seed, sampling=sampling)`. The answer is the best run, with the `seconds` of the
        fit and every run as `runs`; the `trace` of a run is the cost at the start and after
        every iteration. `hierarchical` solves the offsets, scalings and sigmas the problem
        marks (the column `parameterType` of its parameter table) in closed form at every
        evaluation, and the optimizer searches the other estimated parameters; `x` holds
        every estimated parameter, the inner ones at their optimum, whose ids are
        `inner_parameters`.
        """

    def draw_starts(
        self,
        count: int,
        *,
        seed: int = 0,
        sampling: Literal["uniform", "prior"] = "uniform",
    ) -> list[list[float]]:
        """Points drawn with a seed, uniformly in the space of the fit or from the priors.

        With `sampling` `"prior"` a parameter with a prior is drawn from its prior truncated
        at its bounds, every other one uniformly in the space of the fit (since 0.81.0). The
        same seed gives the same points in python, on the command line and in a page.
        """

    @property
    def identity(self) -> dict[str, Any]:
        """The `digest` of the files, the `engine` and the `parameters` of the problem.

        The identity a store of results names (`sbmlsim_core.results`, since 0.81.0).
        """

    def profile(
        self,
        x: Sequence[float] | None = None,
        *,
        parameters: Sequence[str] | None = None,
        settings: Mapping[str, Any] | None = None,
        optimizer: Mapping[str, Any] | None = None,
        threads: int | None = None,
    ) -> dict[str, Any]:
        """The profile likelihood of estimated parameters around a point.

        Every point fits the other parameters again; a scan ends at the threshold of the
        confidence level, at the bound or after `max_points`. `settings` is the walk
        (`alpha`, `degrees_of_freedom`, `initial_step`, `min_step`, `max_step`,
        `step_factor`, `max_cost_fraction`, `max_points`, `flatness`, `reoptimize`),
        `optimizer` the settings of the fits of the points. The answer is the input of
        `fitplots.profiles`.
        """

    def fisher(
        self,
        x: Sequence[float] | None = None,
        *,
        level: float = 0.95,
        jacobian: Literal["auto", "sensitivities", "central_differences"] = "auto",
        step: float | None = None,
        rank_tolerance: float | None = None,
        threads: int | None = None,
    ) -> dict[str, Any]:
        """The Fisher information at a point, its errors, correlations and intervals.

        The answer is the input of `fitplots.correlation`.
        """

    def sensitivity(
        self,
        *,
        method: Literal["sobol", "morris"] = "sobol",
        samples: int | None = None,
        levels: int = 4,
        seed: int = 0,
        objective: bool = True,
        observables: Sequence[str] | None = None,
        conf_level: float = 0.95,
        resamples: int = 100,
    ) -> dict[str, Any]:
        """The global sensitivity of the objective and of observables over the bounds.

        The design is uniform on the scale the fit searches a parameter; Sobol takes
        `samples` base samples (512), Morris `samples` trajectories (64). The answer is the
        input of `fitplots.sensitivity` and `fitplots.sensitivity_matrix` for Sobol.
        """

    def predict(
        self, x: Sequence[float] | None = None, *, points: int = 200
    ) -> list[dict[str, Any]]:
        """Every experiment simulated on a fine grid of times, the observables read off it.

        The curves are the `curves` of `fitplots.observables`.
        """
    def sample(
        self,
        x: Sequence[float] | None = None,
        *,
        starts: Sequence[Sequence[float]] | None = None,
        method: Literal[
            "adaptive_metropolis",
            "parallel_tempering",
            "adaptive_parallel_tempering",
            "ensemble",
            "nuts",
        ] = "adaptive_metropolis",
        samples: int = 1000,
        seed: int = 0,
        zscore: float = 2.0,
        max_seconds: float | None = None,
        proposal: Mapping[str, Any] | None = None,
        tempering: Mapping[str, Any] | None = None,
        ensemble: Mapping[str, Any] | None = None,
        nuts: Mapping[str, Any] | None = None,
    ) -> dict[str, Any]:
        """Samples the posterior by Markov chain Monte Carlo (`sample/1`).

        The chains start at `x` (the nominal values without) or at `starts`, e.g. draws of
        the priors (`starts=problem.draw_starts(4, sampling="prior")`), and sample the space
        of the fit inside the bounds. The answer holds the samples as arrays of numpy,
        `x` and `values` of the shape `(chains, iterations + 1, parameters)`, the
        `log_posterior` and `log_prior` of every sample, the `acceptance` and `betas` of every
        chain, the `swap_rates` and the `diagnostics` (`burn_in`, `ess`, `autocorrelation`).

        The method `"nuts"`, the No-U-Turn sampler with the settings `nuts` (`chains`,
        `tune`, `max_depth`, `target_accept`, `mass_matrix`), reads the gradient of the log
        posterior out of the forward sensitivities of the engine, and its answer also holds
        `nuts`: the iterations `tuned` and the `divergences`, the `step_size` and the
        `gradients` of every chain.
        """
    def predict_ensemble(
        self,
        members: numpy.typing.ArrayLike,
        *,
        levels: Sequence[float] = (0.68, 0.95),
        quantiles: Sequence[float] = (),
        weights: numpy.typing.ArrayLike | None = None,
        noise: bool = False,
        points: int = 200,
        batch: int = 1024,
    ) -> dict[str, Any]:
        """The prediction bands of an ensemble of points of the estimated parameters.

        Every member (the values in the units of the model, as `predict` takes a point) is
        predicted as `predict` does, and every curve is summarized at every time: `median`,
        `mean`, `std`, the central `bands` of the `levels` and the `quantiles` (numpy's linear
        quantiles, numpy's weighted `inverted_cdf` with `weights`), of the `prediction` and,
        with `noise`, of the `observation` with the noise of the measurement. A member whose
        simulations fail is left out and reported in `failures`. The answer is the input of
        `fitplots.prediction_bands`.
        """
    def select(
        self,
        space: str | PathLike[str] | Sequence[Mapping[str, Any]],
        *,
        method: Literal[
            "forward", "backward", "lateral", "brute_force", "famos"
        ] = "forward",
        criterion: Literal["AIC", "AICc", "BIC"] = "AIC",
        start: str | PathLike[str] | Mapping[str, Any] | None = None,
        threshold: float = 0.0,
        starts: int = 5,
        seed: int = 0,
        sampling: Literal["uniform", "prior"] = "uniform",
        optimizer: Mapping[str, Any] | None = None,
        max_models: int | None = None,
        max_steps: int | None = None,
        famos: Mapping[str, Any] | None = None,
        hierarchical: bool = False,
        problems: Mapping[str, PetabProblem] | None = None,
        threads: int | None = None,
    ) -> dict[str, Any]:
        """Selects a model among candidates which estimate different parameters (since 0.81.0).

        `space` is the path of a table `model_space.tsv` of petab-select, its text (a str
        with a line break or a tab) or a list of subspaces; a subspace whose problem
        (`model_subspace_petab_yaml`) is a key of `problems` selects in that problem (since
        0.83.0). Every candidate is fitted from `starts` starts (drawn with `seed` and
        `sampling`, as the starts of `fit`), hierarchically with `hierarchical`, and compared
        by the `criterion` of its best fit. A stepwise search starts at `start`: the id of a
        model of the space, a model of petab-select (a mapping, or the path of its YAML file).
        `famos` are the settings of FAMoS (`critical_parameter_sets`, `swap_parameter_sets`,
        `method_scheme`, `n_reattempts`, `consecutive_laterals`). The answer holds every
        candidate fitted (its `problem`, `parameters`, `estimated`, `inner_parameters`, `x`,
        `objective`, `criteria` and `runs`), the `steps` of the search with their `method`, the
        `ranking` with the Akaike weights, the id of the model `selected` and why the search
        `stop`ped.
        """

class BatchExecutor:
    """A reusable batch pool. Concurrent calls raise RuntimeError."""

    def simulate_many(
        self, requests: Iterable[dict[str, Any]]
    ) -> list[SimulationOutput | PointError]:
        """Simulates requests in order, retaining worker instances."""

    def simulate_prepared(
        self, prepared: PreparedSimulation, points: Iterable[Sequence[float]]
    ) -> list[SimulationOutput | PointError]:
        """Runs numeric rows in order, retaining workers and prepared plans.

        The row `i` draws the draws of distrib of the child seed `i` of the seed of the
        request, the seed itself for the row 0, so every row draws its own. The rows of a
        request of the method of Gillespie are its replicates in the same way.
        """

    def simulate_plans(
        self, plans: Iterable[tuple[PreparedSimulation, Sequence[float]]]
    ) -> list[SimulationOutput | PointError]:
        """Runs prepared requests with their own values in order, retaining workers."""

    def close(self) -> None:
        """Releases resources; further submissions raise RuntimeError."""

    def __enter__(self) -> BatchExecutor: ...
    def __exit__(self, exc_type: Any, exc_value: Any, traceback: Any) -> None: ...

class Runtime:
    """Load models using the selected compilation backend."""

    def __init__(
        self,
        max_memory_bytes: int | None = None,
        *,
        timeout_ms: int | None = None,
        cache: bool = True,
        cache_dir: str | PathLike[str] | None = None,
        backend: Literal["native-jit", "native-c", "native-tiered"] = "native-jit",
    ) -> None:
        """A positive timeout bounds each native execution. None or zero disables it.

        `backend`: "native-jit" compiles a model in the process (Cranelift), without a C
        compiler, and takes the C target for a model the JIT does not compile (delays);
        "native-c" compiles C with the C compiler of the machine; "native-tiered" starts on the
        JIT and takes the library of the C target when it is compiled. All compute the same
        bits.
        """

    @property
    def backend(self) -> Literal["native-jit", "native-c", "native-tiered"]:
        """The chosen native backend."""

    def load_sbml(
        self, sbml: str, *, driven: Sequence[str] = (), parameter_jacobian: bool = False
    ) -> LoadedModel:
        """Compile and load SBML with this backend."""

    @property
    def cache_dir(self) -> Path | None:
        """The active cache directory, or None if disabled or unavailable."""

    def load(self, wasm: bytes, description: dict[str, Any]) -> LoadedModel:
        """Raises LoadError for portable bytecode. Use load_compiled or load_sbml."""

    def load_compiled(self, compiled: CompiledModel) -> LoadedModel:
        """Loads a model of compile_sbml with the backend of the runtime.

        The JIT compiles it with the options of compile_sbml; its C is the library
        of the C target (backend "native-c", "native-tiered" and a model the JIT
        does not compile).
        """

def compile_sbml(
    sbml: str,
    *,
    optimize: bool = True,
    jacobian: str = "auto",
    parameter_jacobian: bool = True,
    driven: Sequence[str] = (),
    cache_dir: str | PathLike[str] | None = None,
) -> CompiledModel:
    """Generates native model code and its description from an SBML Level 3 document.

    `driven` are the ids of the species to drive: each follows the path
    `X__value + X__slope * (time - driven__t_ref)` of three parameters, with the accumulator
    state `X__exchange`. `cache_dir` optionally reuses portable compiler artifacts.
    """

def validate_sbml(
    sbml: str,
    *,
    sources: dict[str, str] | None = None,
    options: dict[str, bool] | None = None,
) -> dict[str, Any]:
    """Run selected Level 3 Core checks. Use libSBML for comprehensive validation."""

def model_info(
    sbml: str, *, sources: Callable[[str], str] | None = None
) -> dict[str, Any]:
    """What sbmlsim reads of the model of an SBML document, the contract `modelinfo/1`.

    Any level and version; a composed model of `comp` is flattened, the documents of its
    external model definitions given by `sources` (the source, joined with the directory of
    the document which names it, to its text). The units in the order sbmlsim sets them
    (`kind` `uid`, `quotient`, `text` or `derived`), the unit definitions with their
    expressions, the entities, rules, initial assignments, reactions and events (their maths as
    MathML of selections), and whether a math reads the time. Raises `CompileError` for a
    document the reader refuses.
    """

def flatten_comp(sbml: str, *, sources: Callable[[str], str] | None = None) -> str:
    """The text of a composed model flattened into SBML core, the text itself without `comp`."""

def with_parameters(sbml: str, parameters: Sequence[tuple[str, float]]) -> str:
    """The text of a model with constant parameters added to its list of parameters.

    Raises `ValueError` for a parameter of the id of an entity of the model.
    """

def compile_plans(
    request: str,
    model: CompiledModel | LoadedModel | Mapping[str, Any] | None = None,
    models: dict[str, CompiledModel | LoadedModel | Mapping[str, Any]] | None = None,
) -> str:
    """The JSON text of the plans `plan/1` of the JSON text of a request `scan/1`."""

def runtime_wasm() -> dict[str, bytes]:
    """The bytes of `engine.wasm`, `mathlib.wasm` and `compiler.wasm` this extension embeds."""

def plot_wasm() -> bytes:
    """The bytes of `plot.wasm` this extension embeds, the renderer of the figures in a page.

    A page renders a `figure/1` spec with it to the SVG `render_svg` gives, byte for byte.
    """

def fit_models(
    models: Mapping[str, LoadedModel],
    request: dict[str, Any],
    *,
    threads: int | None = None,
    on_run: Callable[[int, dict[str, Any]], None] | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
) -> dict[str, Any]:
    """Fits several models to data, each condition of the request on the model it names.

    `observe` answers the observables of the host, as `LoadedModel.fit` takes it.
    """

def fit_problem_of_models(
    models: Mapping[str, LoadedModel],
    request: dict[str, Any],
    *,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
) -> FitProblem:
    """The problem of a fit of several models, for an optimizer which stays in python.

    `observe(question)` answers the observables of the host of a request whose curves read
    them (the reduction `host`, sbmlsim's `Custom`) at every evaluation, the question and the
    answer in the shapes of `Scan.ask` and `Scan.tell_observed`: `{"observables": [id, ...],
    "points": [{"index", "time", "columns"}, ...], "scalars": []}`, one point per condition
    of a curve of the host (`index` is `evaluation * conditions + condition` of the
    evaluations of one batch: one of the residuals, one per parameter of the finite
    differences of a jacobian of the trust region, one per member of a generation of an
    evolution), answered by
    `{"values": {id: [value of every point]}, "errors": [{"observable", "index",
    "message"}]}`; a curve whose host failed or answered no value is the residual of a failed
    evaluation. The jacobian of such a curve is the one of the finite differences, a request
    of the sensitivities is refused.
    """

def chaos_expansion(
    d: int, degree: int, *, q: float = 1.0, max_interaction: int | None = None
) -> numpy.typing.NDArray[numpy.int64]:
    """The multi-indices of a truncated basis of a polynomial chaos expansion."""

def chaos_design_matrix(
    u: numpy.typing.ArrayLike,
    multi_indices: numpy.typing.ArrayLike,
    *,
    threads: int | None = None,
) -> numpy.typing.NDArray[numpy.float64]:
    """The values of the terms of a basis at points of the unit cube."""

def chaos_predict(
    u: numpy.typing.ArrayLike,
    multi_indices: numpy.typing.ArrayLike,
    coefficients: numpy.typing.ArrayLike,
    *,
    threads: int | None = None,
) -> numpy.typing.NDArray[numpy.float64]:
    """The values of a polynomial chaos expansion at points of the unit cube."""

def chaos_fit(
    u: numpy.typing.ArrayLike,
    y: numpy.typing.ArrayLike,
    *,
    degree: int = 5,
    q: float = 1.0,
    max_interaction: int | None = None,
    parameters: list[str] | None = None,
    threads: int | None = None,
) -> dict[str, Any]:
    """The fit of a polynomial chaos expansion of every element of an output (since 0.46.0)."""

def chaos_supported(n: int, terms: int) -> bool:
    """Whether `n` points support a basis of `terms` terms (since 0.46.0)."""

CHAOS_MAX_TERMS: int
"""The largest basis of an expansion (since 0.46.0)."""

CHAOS_POINTS_PER_TERM: float
"""The fewest points per term of the basis of a candidate degree of a fit (since 0.46.0)."""

CHAOS_RANK_TOLERANCE: float
"""The relative tolerance of the rank of the design matrix of a fit (since 0.46.0)."""

def render_svg(spec: str) -> str:
    """The SVG of a figure given as the JSON text of a `figure/1` spec.

    Raises `ValueError` with the path and message of an invalid spec.
    """

def render_png(spec: str, dpi: float = 144.0, threads: int | None = None) -> bytes:
    """The PNG of a figure at `dpi`, of its drawn size (`figure_geometry`) times `dpi / 72`.

    It is drawn and encoded on at most `threads` threads (since 0.50.0): every CPU of the
    process without, or the number of the variable `SBMLSIM_CORE_PNG_THREADS`; the PNG is the
    same on any number.

    Raises `ValueError` for an invalid spec or fewer than one thread, `TypeError` for threads
    which are no int (a bool, a float), and `RuntimeError` for a figure which cannot be
    rasterized, e.g. an image of more than 64 Mpx.
    """

def figure_geometry(spec: str) -> dict[str, Any]:
    """The drawn size, panels, scales and legend entries of a figure in its pixels.

    `width` and `height` are the size the figure is drawn at, the size of the spec grown by
    the legends outside the plots.
    """

def pick(spec: str, x: float, y: float, radius: float = 8.0) -> dict[str, Any] | None:
    """The data point nearest to the pixel `(x, y)` within `radius` pixels, or `None`."""

def text_width(
    text: str, size: float, bold: bool = False, family: str = "sans"
) -> float:
    """The width in pixels of `text` at the font size `size` px in Inter, the figure layout measure.

    Since 0.28.0. The width of a text of several lines is the width of its widest line.
    `family` (since 0.31.1) is `sans`, Inter, or `monospace`, the family of a text element
    whose every character is 0.6 of the size wide; another raises `ValueError`.
    """

def series_color(index: int, count: int) -> str:
    """The colour (`#rrggbb`) of the element `index` of the `count` cycled elements of a plot.

    The colour the renderer gives an element without a colour of its own (since 0.82.0). The
    elements of the cycle (curves, bars, bands and areas without a `color`) take the colours
    of the ramp of sbmlsim-web by their position among them, so a caller gives another element
    the colour of one of them, e.g. the prediction band of a band of the cycle. Raises
    `ValueError` for an `index` which is not below `count`.
    """

def color_scale(
    name: str | Sequence[tuple[float, str]],
    low: float,
    high: float,
    values: Sequence[float],
    center: float | None = None,
    log: bool = False,
    start: float = 0.0,
    end: float = 1.0,
    gamma: float | None = None,
) -> list[str]:
    """The colours (`#rrggbb`) of `values` on a colour scale.

    `name` is a name of `COLOR_SCALES`, or (since 0.31.0) the colour map as stops
    `[(0.0, "#rrggbb"), (0.3, "#rrggbb"), ..., (1.0, "#rrggbb")]`, matplotlib's
    `LinearSegmentedColormap.from_list`: at least two, the first at 0 and the last at 1, the
    positions not decreasing; its 256 colours interpolated linearly in sRGB between them.

    The values `low..high` take the part `start..end` of the colour map (since 0.28.0), e.g.
    `end=0.85` for the lines of a scan which leave out the lightest colours.

    `gamma` (since 0.33.0) makes the scale a power scale, matplotlib's `PowerNorm`: a value at
    the share `t` of the scale takes the colour at `t ** gamma`.

    Raises `ValueError` for an unknown name, for stops which are no colour map, for a part
    which is not `0 <= start < end <= 1` and for a `gamma` which is not positive.
    """

def image_png(pixels: numpy.typing.ArrayLike) -> str:
    """The `png` of an image element of a figure (since 0.34.0): the base64 of a PNG.

    `pixels` is an RGB or RGBA image, an array of shape `(rows, columns, 3)` or
    `(rows, columns, 4)` whose first row is the top of the image, of integers from 0 to 255 or
    of numbers from 0 to 1, as matplotlib's `imshow` reads an image.

    Raises `ValueError` for another shape, for values out of their range and for an image of
    more than 64 Mpx.
    """

def fitplot(plot: str, input: str) -> str:
    """The JSON text of the `figure/1` spec of a plot of a fit for the JSON text of its input.

    `plot` is one of `FIT_PLOTS`; `sbmlsim_core.fitplots` gives the spec as a chart. Raises
    `ValueError` for a plot which is not known and an input which is refused, with the path of
    the field and what is wrong.
    """

def thin_kept_points(
    x: numpy.typing.ArrayLike,
    y: numpy.typing.ArrayLike,
    tolerance: float,
    keep: numpy.typing.ArrayLike | None = None,
) -> numpy.typing.NDArray[numpy.bool_]:
    """The points of a line which are kept, Ramer-Douglas-Peucker (since 0.35.0).

    The first and the last point, the ones of `keep`, every point which is not finite and
    its neighbours, and the points which keep every other one within `tolerance` of the
    segment between the points kept around it, on every row of `y` (a two-dimensional
    array, a row per column of the line over `x`). The core of `kept_points` of
    `sbmlsim_core.chart.thinning`.

    Raises `ValueError` for rows of another length than `x`, for no row, and for a `keep`
    of another length.
    """

def sensitivity_sobol_sequence(
    d: int, n: int, *, seed: int | None, skip: int = 0
) -> numpy.typing.NDArray[numpy.float64]:
    """The points `skip..skip + n` of the Sobol' sequence of `d` dimensions (since 0.37.0).

    The sequence of `scipy.stats.qmc.Sobol(d, bits=30)`, a row per point: bit for bit scipy's
    without scrambling (`seed=None`), scrambled as scipy scrambles it (LMS+shift) with the
    draws of `seed`. At most 2048 dimensions and `2^30` points.

    Raises `ValueError` for arguments out of range.
    """

def sensitivity_saltelli(
    d: int, n: int, *, seed: int | None, second_order: bool = False, skip: int = 0
) -> numpy.typing.NDArray[numpy.float64]:
    """The matrix of Saltelli of `d` parameters on the unit cube (since 0.37.0).

    The design of `SALib.sample.sobol.sample` on the Sobol' sequence of `2 d` dimensions of
    `sensitivity_sobol_sequence`: `n (d + 2)` points, `n (2 d + 2)` with the second order.

    Raises `ValueError` for arguments out of range, e.g. more than 1024 parameters.
    """

def sensitivity_fast_sample(
    d: int,
    n: int,
    *,
    m: int = 4,
    seed: int | None = None,
    phases: Sequence[float] | None = None,
) -> numpy.typing.NDArray[numpy.float64]:
    """The design of the extended FAST of `d` parameters on the unit cube (since 0.37.0).

    The search curves of `SALib.sample.fast_sampler.sample`, `n` points per parameter, with
    the phases of the stream of `seed` or the given phases, one per parameter.

    Raises `ValueError` for `n` not more than `4 m^2`, and unless one of `seed` and `phases`
    is given.
    """

def sensitivity_morris_sample(
    d: int, trajectories: int, *, levels: int = 4, seed: int
) -> numpy.typing.NDArray[numpy.float64]:
    """The design of Morris of `d` parameters on the grid of `levels` levels (since 0.37.0).

    The trajectories of `SALib.sample.morris.sample`, `d + 1` points each, on `[0, 1]`.

    Raises `ValueError` for arguments out of range.
    """

def sensitivity_sobol_indices(
    y: numpy.typing.ArrayLike,
    d: int,
    *,
    second_order: bool = False,
    conf_level: float = 0.95,
    num_resamples: int | None = None,
    seed: int | None = None,
    resamples: numpy.typing.ArrayLike | None = None,
    threads: int | None = None,
) -> dict[str, numpy.typing.NDArray[numpy.float64]]:
    """The Sobol indices of the values of a matrix of Saltelli, every column at once (since 0.37.0).

    `y` has a row per point and a column per element. `S1`, `S1_conf`, `ST` and `ST_conf`
    of the shape `(d, elements)`, with the second order `S2` and `S2_conf` of the shape
    `(d, d, elements)`; the intervals over `num_resamples` (100) resamples of the stream of
    `seed`, or the given `resamples` of the shape `(resamples, n)`.

    The elements are spread over `threads` threads (every CPU of the process by default),
    and an index does not depend on them.

    Raises `ValueError` for values which are no matrix of the design, and unless one of
    `seed` and `resamples` is given.
    """

def sensitivity_fast_indices(
    y: numpy.typing.ArrayLike,
    d: int,
    *,
    m: int = 4,
    conf_level: float = 0.95,
    num_resamples: int | None = None,
    seed: int | None = None,
    resamples: numpy.typing.ArrayLike | None = None,
    threads: int | None = None,
) -> dict[str, numpy.typing.NDArray[numpy.float64]]:
    """The indices of the extended FAST of the values of a FAST design (since 0.37.0).

    `S1`, `S1_conf`, `ST` and `ST_conf` of the shape `(d, elements)`; the intervals over
    windows from starts of the stream of `seed`, or the given `resamples` of the shape
    `(d, resamples)`.

    Raises `ValueError` for values which are no blocks of the design, and unless one of
    `seed` and `resamples` is given.
    """

def sensitivity_morris_effects(
    cube: numpy.typing.ArrayLike,
    y: numpy.typing.ArrayLike,
    *,
    levels: int = 4,
    conf_level: float = 0.95,
    num_resamples: int | None = None,
    seed: int | None = None,
    resamples: numpy.typing.ArrayLike | None = None,
    threads: int | None = None,
) -> dict[str, numpy.typing.NDArray[numpy.float64]]:
    """The elementary effects of the values of a Morris design (since 0.37.0).

    `cube` holds the points of the design, `y` their values. `mu`, `mu_star`, `sigma` and
    `mu_star_conf` of the shape `(d, elements)`; the interval over resamples of the
    trajectories of the stream of `seed`, or the given `resamples` of the shape
    `(d, resamples, trajectories)`.

    Raises `ValueError` for points which are no trajectories, and unless one of `seed` and
    `resamples` is given.
    """

SENSITIVITY_CLASSES: dict[str, list[tuple[str, float]]]
"""The classes of the IPCS with the lower bounds of their absolute values (since 0.46.0)."""

def sensitivity_classify(
    values: numpy.typing.ArrayLike, kind: str = "sensitivity"
) -> list[str | None]:
    """The class of the IPCS of every value, `None` of `NaN` (since 0.46.0)."""

def sensitivity_classification_symbols(
    values: numpy.typing.ArrayLike, kind: str = "sensitivity"
) -> list[str]:
    """The symbol of the class of the IPCS of every value (since 0.46.0)."""

STATS_MIN_POINTS_SUBSET_AGREEMENT: int
"""The points with a ratio `stats_subset_agreement` needs, 10 (since 0.42.0)."""

def stats_sse(residuals: numpy.typing.ArrayLike) -> float:
    """Sum of Squared Errors (SSE) of the residuals, 0 of none (since 0.42.0).

    `sbmlsim.fit.metrics.sse`: the sum of numpy, pairwise, to the last bits.
    """

def stats_mse(residuals: numpy.typing.ArrayLike) -> float:
    """Mean Squared Error (MSE) of the residuals (since 0.42.0).

    Raises `ValueError` without a residual.
    """

def stats_rmse_from_mse(mse: SupportsFloat) -> float:
    """Root Mean Squared Error (RMSE) from the mean squared error (since 0.42.0).

    Raises `ValueError` for a negative MSE.
    """

def stats_aic_from_mse(mse: SupportsFloat, n: int, k: int) -> float:
    """Akaike Information Criterion of a least squares fit, `n ln(MSE) + 2 k` (since 0.42.0).

    `-inf` for an MSE of 0. Raises `ValueError` for a negative MSE and a number of points
    which is not positive.
    """

def stats_bic_from_mse(mse: SupportsFloat, n: int, k: int) -> float:
    """Bayesian Information Criterion of a least squares fit, `n ln(MSE) + k ln(n)` (since 0.42.0).

    `-inf` for an MSE of 0. Raises `ValueError` for a negative MSE and a number of points
    which is not positive.
    """

def stats_r_squared(
    y_observed: numpy.typing.ArrayLike, y_predicted: numpy.typing.ArrayLike
) -> float:
    """Coefficient of determination (R²) of a prediction, `1 - SSE / SST` (since 0.42.0).

    `nan` for fewer than two data points and for data without variance. Raises
    `ValueError` for another number of predictions than of data points.
    """

def stats_fold_counts(
    y_observed: numpy.typing.ArrayLike,
    y_predicted: numpy.typing.ArrayLike,
    fold: SupportsFloat = 2.0,
) -> tuple[int, int]:
    """The points within the fold factor and the points with a ratio (since 0.42.0).

    A point has a ratio with a positive and finite value and prediction, and is within the
    fold factor for `y / fold <= f <= y * fold`. Raises `ValueError` for a fold factor which
    is not larger than 1 and another number of predictions than of data points.
    """

def stats_fold_accepted(
    y_observed: numpy.typing.ArrayLike,
    y_predicted: numpy.typing.ArrayLike,
    fold: SupportsFloat = 2.0,
) -> numpy.typing.NDArray[numpy.float64]:
    """The fold criterion of every point, `Fold(fold).accepted` of sbmlsim (since 0.42.0).

    1 within the fold factor, 0 outside, `nan` for a point without a ratio. Raises
    `ValueError` as `stats_fold_counts`.
    """

def stats_sd_accepted(
    y_observed: numpy.typing.ArrayLike,
    y_predicted: numpy.typing.ArrayLike,
    y_sd: numpy.typing.ArrayLike,
    k: float = 2.0,
) -> numpy.typing.NDArray[numpy.float64]:
    """The uncertainty criterion of every point, `Uncertainty(k).accepted` (since 0.42.0).

    1 for `|y - f| <= k sd`, 0 outside, `nan` for a point without a positive and finite
    standard deviation or with a value or prediction which is not finite. Raises
    `ValueError` for other numbers of predictions or standard deviations than of values.
    """

def stats_gmfe(
    y_observed: numpy.typing.ArrayLike, y_predicted: numpy.typing.ArrayLike
) -> float:
    """The geometric mean fold error `10**mean(|log10(f/y)|)` (since 0.42.0).

    Of the points with a ratio, `nan` without one. Raises `ValueError` for another number
    of predictions than of values.
    """

def stats_afe(
    y_observed: numpy.typing.ArrayLike, y_predicted: numpy.typing.ArrayLike
) -> float:
    """The average fold error `10**mean(log10(f/y))`, the bias as a fold (since 0.42.0).

    Of the points with a ratio, `nan` without one. Raises `ValueError` for another number
    of predictions than of values.
    """

def stats_nrmse(nres: numpy.typing.ArrayLike) -> float:
    """The root mean square of the normalized residuals (since 0.42.0).

    `nan` without one or with one which is not finite, `evaluation._rms` of sbmlsim.
    """

def stats_guest_limits(
    observed: numpy.typing.ArrayLike,
) -> tuple[numpy.typing.NDArray[numpy.float64], numpy.typing.NDArray[numpy.float64]]:
    """The limits of the predicted ratios of Guest et al., `delta = 1` (since 0.42.0).

    The lower and the upper limit of every observed ratio, of the shape of the ratios.
    """

def stats_within_guest(
    observed: numpy.typing.ArrayLike, predicted: numpy.typing.ArrayLike
) -> float:
    """The percentage of the finite predicted ratios within the limits of Guest et al. (since 0.42.0).

    `nan` without a finite predicted ratio. Raises `ValueError` for ratios of other shapes
    and an observed ratio which is not positive and finite.
    """

def stats_subset_agreement(
    y_observed: numpy.typing.ArrayLike, y_predicted: numpy.typing.ArrayLike
) -> tuple[float, float, float, float] | None:
    """The agreement of a subset of the points with a ratio, Bland and Altman (since 0.42.0).

    The bias `mean(log10(f/y))`, the half width `1.96 SD` of the limits of agreement and
    the half widths of the 95% intervals of the bias and of a limit (t quantile of `n - 1`
    degrees of freedom), in decades; `None` for fewer than
    `STATS_MIN_POINTS_SUBSET_AGREEMENT` points with a ratio. Raises `ValueError` for
    another number of predictions than of values.
    """

STATS_DEFAULT_RANK_TOLERANCE: float
"""The fraction of the largest eigenvalue below which an eigenvalue is a direction the data
do not constrain, 1e-8 (since 0.42.0)."""

def stats_gram(jacobian: numpy.typing.ArrayLike) -> numpy.typing.NDArray[numpy.float64]:
    """The Fisher information `J' J` of a jacobian of the residuals by the parameters (since 0.42.0).

    Raises `ValueError` for a jacobian which is not a matrix and numpy's (`array is too
    big`) for an information past what an array holds, of a jacobian of no residuals of
    more parameters than a 64 bit integer squares.
    """

def stats_fisher_statistics(
    information: numpy.typing.ArrayLike,
    cost: float,
    n: int,
    likelihood: bool = False,
    rank_tolerance: float = 1e-8,
) -> dict[str, Any]:
    """The statistics of a Fisher information, `sbmlsim.fit.fisher.FisherInformation` (since 0.42.0).

    `information` is `J' J` of `n` data points with the cost `cost` of the data, of a
    likelihood with `likelihood`. The keys: `sigma2`, the variance of the residuals
    `2 cost / (n - k)` (`nan` for `n <= k`, 1 for a likelihood); `spectrum`, the eigenvalues
    largest first; `rank`, the number of eigenvalues above `rank_tolerance` times the
    largest one; `condition`, the ratio of the largest to the smallest eigenvalue (`inf` of
    a smallest one which is not positive); `covariance`, `sigma2` times the pseudo-inverse
    of the information, `(k, k)`; `standard_errors`, `nan` of a variance which is not
    positive (zero allowed of an identifiable information); `correlation`,
    `cov_ij / (sd_i sd_j)`, `(k, k)`. Raises `ValueError` for an information which is not
    a square, finite and symmetric matrix of at least one parameter.
    """

def stats_fisher_intervals(
    values: numpy.typing.ArrayLike,
    standard_errors: numpy.typing.ArrayLike,
    scales: Sequence[Any],
    level: float = 0.95,
    dof: float | None = None,
) -> tuple[numpy.typing.NDArray[numpy.float64], numpy.typing.NDArray[numpy.float64]]:
    """The lower and upper bounds of the intervals of the parameters (since 0.42.0).

    `value ± q SE` on the scale of every parameter, transformed back into the units of the
    model, with the quantile `q` of the t distribution of `dof` degrees of freedom (`nan`
    intervals for `dof <= 0`), of the normal distribution without (a likelihood, the
    credible intervals of the Laplace approximation). Raises `ValueError` for another
    number of standard errors or scales than of values and for an unknown scale. A scale
    is a name of `sbmlsim.fit.options.ParameterScaleType` (`"LINEAR"`, `"LOG"`, `"LOG10"`),
    of PEtab (`"lin"`, `"log"`, `"log10"`) or a member of an enum of these names.
    """

def stats_fisher_relative_errors(
    values: numpy.typing.ArrayLike,
    standard_errors: numpy.typing.ArrayLike,
    scales: Sequence[Any],
) -> numpy.typing.NDArray[numpy.float64]:
    """The standard errors relative to the values, `FisherInformation.relative_errors` (since 0.42.0).

    `|SE / value|` on the linear scale, `SE` on the natural and `ln(10) SE` on the decadic
    logarithm. Raises `ValueError` as `stats_fisher_intervals`.
    """

def stats_fisher_decomposition(
    information: numpy.typing.ArrayLike,
) -> tuple[numpy.typing.NDArray[numpy.float64], numpy.typing.NDArray[numpy.float64]]:
    """The decomposition the statistics of a Fisher information come from (since 0.44.0).

    The eigenvalues, largest first, and the pseudo-inverse (numpy's, the eigenvalues cut at
    `1e-15` of the largest) of one eigendecomposition, `FisherInformation.spectrum` and
    `.inverse`: `stats_fisher_statistics(m, ...)` is
    `stats_fisher_statistics_of_decomposition(*stats_fisher_decomposition(m), ...)` to the
    bit. Raises `ValueError` as `stats_fisher_statistics`.
    """

def stats_fisher_statistics_of_decomposition(
    spectrum: numpy.typing.ArrayLike,
    inverse: numpy.typing.ArrayLike,
    cost: float,
    n: int,
    likelihood: bool = False,
    rank_tolerance: float = 1e-8,
) -> dict[str, Any]:
    """The statistics of a Fisher information from its decomposition (since 0.44.0).

    The dictionary of `stats_fisher_statistics` from the eigenvalues `spectrum` (largest
    first) and the pseudo-inverse `inverse` instead of the matrix, as `FisherInformation`
    derives them from a record which stores them, so a decomposition of LAPACK gives the
    numbers it was written with, to the bit. The pseudo-inverse is taken as it is, without a
    check of its symmetry or of its values. Raises `ValueError` for eigenvalues which are not
    a vector of one value per row of the square pseudo-inverse and eigenvalues which are not
    largest first.
    """

@overload
def stats_norm_cdf(x: float) -> float: ...
@overload
def stats_norm_cdf(
    x: numpy.typing.ArrayLike,
) -> float | numpy.typing.NDArray[numpy.float64]: ...
def stats_norm_cdf(
    x: numpy.typing.ArrayLike,
) -> float | numpy.typing.NDArray[numpy.float64]:
    """The distribution function of the standard normal distribution, `scipy.stats.norm.cdf` (since 0.44.0).

    Value by value of an array of any shape: a float of a number (or an array of no
    dimension), an array of numpy of the shape of another array; `nan`, the infinities and
    the arguments outside of the domain as scipy gives them.
    """

@overload
def stats_norm_ppf(q: float) -> float: ...
@overload
def stats_norm_ppf(
    q: numpy.typing.ArrayLike,
) -> float | numpy.typing.NDArray[numpy.float64]: ...
def stats_norm_ppf(
    q: numpy.typing.ArrayLike,
) -> float | numpy.typing.NDArray[numpy.float64]:
    """The quantile of the standard normal distribution, `scipy.stats.norm.ppf` (since 0.44.0).

    Value by value of an array of any shape: a float of a number (or an array of no
    dimension), an array of numpy of the shape of another array; `nan`, the infinities and
    the arguments outside of the domain as scipy gives them.
    """

@overload
def stats_erf(x: float) -> float: ...
@overload
def stats_erf(
    x: numpy.typing.ArrayLike,
) -> float | numpy.typing.NDArray[numpy.float64]: ...
def stats_erf(
    x: numpy.typing.ArrayLike,
) -> float | numpy.typing.NDArray[numpy.float64]:
    """The error function, `scipy.special.erf` (since 0.44.0).

    Value by value of an array of any shape: a float of a number (or an array of no
    dimension), an array of numpy of the shape of another array; `nan`, the infinities and
    the arguments outside of the domain as scipy gives them.
    """

@overload
def stats_gamma(x: float) -> float: ...
@overload
def stats_gamma(
    x: numpy.typing.ArrayLike,
) -> float | numpy.typing.NDArray[numpy.float64]: ...
def stats_gamma(
    x: numpy.typing.ArrayLike,
) -> float | numpy.typing.NDArray[numpy.float64]:
    """The gamma function, `scipy.special.gamma` (since 0.44.0).

    Value by value of an array of any shape: a float of a number (or an array of no
    dimension), an array of numpy of the shape of another array; `nan`, the infinities and
    the arguments outside of the domain as scipy gives them.
    """

@overload
def stats_t_cdf(x: float, df: float) -> float: ...
@overload
def stats_t_cdf(
    x: numpy.typing.ArrayLike, df: numpy.typing.ArrayLike
) -> float | numpy.typing.NDArray[numpy.float64]: ...
def stats_t_cdf(
    x: numpy.typing.ArrayLike, df: numpy.typing.ArrayLike
) -> float | numpy.typing.NDArray[numpy.float64]:
    """The distribution function of the Student t distribution of `df` degrees of freedom, `scipy.stats.t.cdf` (since 0.44.0).

    `x` and `df` of any shapes broadcast against each other as scipy broadcasts them: a
    float of two numbers, an array of numpy of the broadcast shape else; `nan`, the
    infinities and the arguments outside of the domain as scipy gives them. Raises
    `ValueError` with the message of scipy for shapes which do not broadcast.
    """

@overload
def stats_t_ppf(q: float, df: float) -> float: ...
@overload
def stats_t_ppf(
    q: numpy.typing.ArrayLike, df: numpy.typing.ArrayLike
) -> float | numpy.typing.NDArray[numpy.float64]: ...
def stats_t_ppf(
    q: numpy.typing.ArrayLike, df: numpy.typing.ArrayLike
) -> float | numpy.typing.NDArray[numpy.float64]:
    """The quantile of the Student t distribution of `df` degrees of freedom, `scipy.stats.t.ppf` (since 0.44.0).

    `q` and `df` of any shapes broadcast against each other as scipy broadcasts them: a
    float of two numbers, an array of numpy of the broadcast shape else; `nan`, the
    infinities and the arguments outside of the domain as scipy gives them. Raises
    `ValueError` with the message of scipy for shapes which do not broadcast.
    """

@overload
def stats_chi2_cdf(x: float, df: float) -> float: ...
@overload
def stats_chi2_cdf(
    x: numpy.typing.ArrayLike, df: numpy.typing.ArrayLike
) -> float | numpy.typing.NDArray[numpy.float64]: ...
def stats_chi2_cdf(
    x: numpy.typing.ArrayLike, df: numpy.typing.ArrayLike
) -> float | numpy.typing.NDArray[numpy.float64]:
    """The distribution function of the chi-squared distribution of `df` degrees of freedom, `scipy.stats.chi2.cdf` (since 0.44.0).

    `x` and `df` of any shapes broadcast against each other as scipy broadcasts them: a
    float of two numbers, an array of numpy of the broadcast shape else; `nan`, the
    infinities and the arguments outside of the domain as scipy gives them. Raises
    `ValueError` with the message of scipy for shapes which do not broadcast.
    """

@overload
def stats_chi2_ppf(q: float, df: float) -> float: ...
@overload
def stats_chi2_ppf(
    q: numpy.typing.ArrayLike, df: numpy.typing.ArrayLike
) -> float | numpy.typing.NDArray[numpy.float64]: ...
def stats_chi2_ppf(
    q: numpy.typing.ArrayLike, df: numpy.typing.ArrayLike
) -> float | numpy.typing.NDArray[numpy.float64]:
    """The quantile of the chi-squared distribution of `df` degrees of freedom, `scipy.stats.chi2.ppf` (since 0.44.0).

    `q` and `df` of any shapes broadcast against each other as scipy broadcasts them: a
    float of two numbers, an array of numpy of the broadcast shape else; `nan`, the
    infinities and the arguments outside of the domain as scipy gives them. Raises
    `ValueError` with the message of scipy for shapes which do not broadcast.
    """

def stats_posterior_laplace(
    precision: numpy.typing.ArrayLike,
    pids: Sequence[str] | None = None,
    opid: str | None = None,
    rank_tolerance: float = 1e-8,
) -> numpy.typing.NDArray[numpy.float64]:
    """The covariance of the Laplace approximation of a posterior of its precision (since 0.42.0).

    `sbmlsim.fit.posterior.posterior_laplace` from the precision on. Raises `ValueError` with
    its message for a direction the precision does not constrain, the parameters named by
    `pids` (by their indices without) and the message prefixed by `opid`, and for a
    precision which is not a square finite matrix of at least one parameter.
    """

def stats_rank_correlation(
    r: numpy.typing.ArrayLike,
) -> numpy.typing.NDArray[numpy.float64]:
    """The Spearman rank correlation `6 / π asin(r / 2)` of a correlation (since 0.42.0).

    `ParameterPosterior.rank_correlation`: `r` clipped to `[-1, 1]`, the diagonal 1,
    symmetrized. Raises `ValueError` for a matrix which is not square.
    """

def stats_normal_correlation(
    r: numpy.typing.ArrayLike,
) -> numpy.typing.NDArray[numpy.float64]:
    """The correlation of the normal scores of a posterior (since 0.42.0).

    `ParameterPosterior.normal_correlation`: the symmetric part of `r`, the diagonal 1.
    Raises `ValueError` for a matrix which is not square.
    """

def stats_log_sd(scale: Any, sd: float) -> float:
    """The standard deviation of the natural logarithm of an SD on a scale (since 0.42.0).

    `ln(10) sd` on `LOG10`, `sd` otherwise. Raises `ValueError` for an unknown scale.
    """

def stats_lognormal_cv(sigma: float) -> float:
    """The coefficient of variation `sqrt(exp(sigma²) - 1)` of a log-normal (since 0.42.0)."""

def stats_mean_se(x: numpy.typing.ArrayLike) -> tuple[float, float, int]:
    """The mean, its standard error `s / sqrt(n)` and the number of draws (since 0.42.0).

    `sbmlsim.uncertainty.statistics.mean_se`: the draws which are `NaN` dropped, `nan`
    without draws, the error `nan` without two of them and of infinite draws.
    """

def stats_sd_se(x: numpy.typing.ArrayLike) -> tuple[float, float, int]:
    """The standard deviation, its standard error and the number of draws (since 0.42.0).

    `sbmlsim.uncertainty.statistics.sd_se`, the error by the delta method with the fourth
    central moment: `nan` without two draws and of infinite draws. Raises `OverflowError`
    for a fourth power of the standard deviation past the largest double, as python does.
    """

def stats_quantile(x: numpy.typing.ArrayLike, q: float) -> float:
    """The quantile `q` of the draws which are not `NaN`, `np.nanquantile` (since 0.42.0).

    numpy's linear method, `nan` without draws. Raises `ValueError` for a probability
    outside [0, 1].
    """

def stats_quantiles(
    x: numpy.typing.ArrayLike, qs: numpy.typing.ArrayLike
) -> numpy.typing.NDArray[numpy.float64]:
    """The quantiles `qs` of the draws which are not `NaN`, `np.nanquantile` (since 0.42.0).

    A one-dimensional array of a quantile per value of `qs` in the order numpy ravels it,
    whatever the shape of `qs` (`np.nanquantile` keeps it). Raises `ValueError` as
    `stats_quantile`.
    """

def stats_prediction_band(
    values: numpy.typing.ArrayLike,
    kind: str,
    probabilities: numpy.typing.ArrayLike,
    a: float = 0.0,
    b: float = 0.0,
    s: float = 0.0,
) -> numpy.typing.NDArray[numpy.float64]:
    """The prediction band of the observations of draws under an error model (since 0.82.0).

    `values` are the values of an observable of the shape `(draws, times)`; the result is the
    quantiles of `probabilities` (each in (0, 1)) of the mixture over the draws of the noise
    of the kind (`additive` `N(f, a^2)`, `proportional` `N(f, (b f)^2)`, `combined`
    `N(f, a^2 + (b f)^2)`, `log` `ln y ~ N(ln f, s^2)`), of the shape
    `(probabilities, times)`. A draw which is not finite, and for `log` one which is not
    positive, is no member; a time without a member is `nan`. Raises `ValueError` for values
    which are no matrix, an unknown kind, a parameter of the kind which is negative or not
    finite and a probability outside (0, 1).
    """

def stats_quantile_ci(
    x: numpy.typing.ArrayLike, q: float, level: float = 0.95
) -> tuple[float, float, float, int]:
    """A quantile, the ends of its interval and the number of draws (since 0.42.0).

    `sbmlsim.uncertainty.statistics.quantile_ci`: the order statistics of the ranks of the
    binomial distribution, an end beyond the draws `nan`, all `nan` without draws. Raises
    `ValueError` for a probability outside [0, 1] and a level outside [-1, 1].
    """

def stats_first_order_given_data(
    x: numpy.typing.ArrayLike, y: numpy.typing.ArrayLike, n_bins: int | None = None
) -> float:
    """The first-order index of an input from given draws, by binning (since 0.42.0).

    `sbmlsim.uncertainty.statistics.first_order_given_data`: `nan` with fewer than 8
    finite pairs and an output without variance. Raises `ValueError` for draws of other
    lengths and no bins, `IndexError` for one draw against several and `OverflowError` for
    a square of a bin past the largest double, as the python does.
    """

def stats_precise(values: numpy.typing.ArrayLike, rel_tol: float) -> tuple[bool, float]:
    """Whether the draws of an output are precise enough, and the largest width (since 0.42.0).

    `_precise` of `sbmlsim.uncertainty.propagation`: the half widths of the 95 % intervals
    of the mean, the standard deviation and the 5 % and 95 % quantiles relative to the
    standard deviation. Raises `OverflowError` as `stats_sd_se`.
    """

def stats_interval_parameters(
    low: SupportsFloat,
    high: SupportsFloat,
    level: SupportsFloat = 0.95,
    *,
    lognormal: bool,
) -> tuple[float, float]:
    """The parameters of the distribution of a reported interval (since 0.42.0).

    `Uncertain.interval`: the median and the coefficient of variation of a log-normal, the
    mean and the standard deviation of a normal. Raises `ValueError` for a level outside
    (0, 1), an empty interval and a log-normal one which is not positive,
    `ZeroDivisionError` for a level whose quantile is 0 and `OverflowError` for an
    exponential past the largest double, as the python does.
    """

STATS_PSD_RTOL: float
"""The tolerance of the smallest eigenvalue of a positive semi-definite matrix relative to the
largest one, `PSD_RTOL` of `sbmlsim.uncertainty.covariance`, 1e-10 (since 0.42.0)."""

STATS_EPS: float
"""The distance of the points of the copula from the ends of the unit interval, 1e-12
(since 0.42.0)."""

def stats_unit_points(
    d: int,
    n: int,
    *,
    design: Literal["sobol", "lhs", "random"] = "sobol",
    seed: int,
    start: int = 0,
) -> numpy.typing.NDArray[numpy.float64]:
    """`n` points of the unit cube of `d` dimensions, `n` rows of `d` columns (since 0.42.0).

    `unit_points` of `sbmlsim.uncertainty.draws` on the streams of sbmlsim-core: `sobol`
    (the scrambled Sobol' sequence, from the point `start`), `lhs` (a Latin hypercube) or
    `random` (xoshiro256++, from the point `start`, which the stream jumps to in a time
    logarithmic in it). Raises `ValueError` for another design, a Latin hypercube after
    `start`, a negative seed, `d` or `n` with the messages of scipy and numpy, a negative
    `start` of random points and numpy's (`array is too big`) for points past what an array
    holds, `OverflowError` for a negative `start` of the Sobol' sequence, as scipy does.
    """

def stats_copula(
    u: numpy.typing.ArrayLike, r: numpy.typing.ArrayLike
) -> numpy.typing.NDArray[numpy.float64]:
    """The Gaussian copula of the correlation `r` on the points `u` (since 0.42.0).

    The copula of `draw` of `sbmlsim.uncertainty.draws`: `Φ(Φ⁻¹(clip(u)) Fᵀ)` with the factor
    `F` of `r`, the points themselves for a correlation which is the identity. Raises
    `ValueError` for points which are not a matrix or a correlation of another size.
    """

def stats_normal_score_rho(
    m: float,
    a: tuple[str, float, float],
    b: tuple[str, float, float],
    scale: Literal["linear", "log"] = "linear",
) -> float:
    """The coefficient of the normal scores of the covariance `m` of two marginals (since 0.42.0).

    The marginals are `(family, mean, sd)` of `_moments` of `sbmlsim.uncertainty.draws`,
    `normal` or `log-normal`, the covariance on the scale `linear` or `log`. Raises
    `ValueError` of `math.log1p` and `ZeroDivisionError` as the python does.
    """

def stats_nearest_correlation(
    matrix: numpy.typing.ArrayLike, max_iterations: int = 100, tol: float = 1e-10
) -> numpy.typing.NDArray[numpy.float64]:
    """The nearest correlation matrix in the Frobenius norm, Higham 2002 (since 0.42.0).

    `nearest_correlation` of `sbmlsim.uncertainty.covariance`.
    """

def stats_is_psd(matrix: numpy.typing.ArrayLike, rtol: float = 1e-10) -> bool:
    """Whether a symmetric matrix is positive semi-definite, `_is_psd` (since 0.42.0)."""

def stats_validate_covariance(
    targets: Sequence[object],
    matrix: numpy.typing.ArrayLike,
    *,
    kind: Literal["covariance", "correlation"] = "covariance",
    units: Iterable[str | None] | None = None,
) -> None:
    """Check the matrix of a `Covariance` of the targets, `Covariance._validate` (since 0.42.0).

    Raises `ValueError` with the message of the python for a matrix which is not valid.
    """

STATS_MARGIN: float
"""The margin of a threshold by default, `MARGIN` of `sbmlsim.uncertainty.testing`, 0.05
(since 0.42.0)."""

STATS_MAX_NEEDED: int
"""The most draws `stats_needed` searches, `MAX_NEEDED`, 2**26 (since 0.42.0)."""

STATS_BISECTIONS: int
"""The bisections of each end of the confidence sequence, `BISECTIONS`, 52 (since 0.42.0)."""

STATS_MIXTURE: tuple[float, float]
"""The Jeffreys mixture `(a, b)` of the confidence sequence, `MIXTURE`, (0.5, 0.5) (since
0.42.0)."""

def stats_p_values(
    satisfied: numpy.typing.ArrayLike,
    p0: float,
    side: Literal["greater", "less", "equivalent"],
    margin: float = 0.05,
) -> numpy.typing.NDArray[numpy.float64]:
    """The anytime-valid p-values of a probability after every number of draws (since 0.42.0).

    `_Prefixes.p_values` and `_p_values` of `sbmlsim.uncertainty.testing`, from whether every
    draw satisfies the hypothesis (`np.asarray(satisfied, dtype=bool)`): `greater` of
    `P > p0`, `less` of `P < p0` and `equivalent` of `|P - p0| < margin` (the larger p-value
    of the two one-sided tests of the ends of the margin). Raises `ValueError` for another
    side.
    """

def stats_confidence_sequence(
    satisfied: numpy.typing.ArrayLike, level: float = 0.95
) -> tuple[float, float]:
    """The confidence sequence of a probability after the draws (since 0.42.0).

    `confidence_sequence` of `sbmlsim.uncertainty.testing`: the lower and the upper end of the
    intersection of the confidence sets of every number of draws, `(0, 1)` without draws.
    Raises the `ZeroDivisionError` and the `ValueError` of `math.log(1 / (1 - level))` of
    python.
    """

def stats_decide(p_values: numpy.typing.ArrayLike, alpha: float) -> int | None:
    """The number of draws at which a p-value first is at most `alpha` (since 0.42.0)."""

def stats_decision(
    p_greater: numpy.typing.ArrayLike,
    p_less: numpy.typing.ArrayLike,
    p_equivalent: numpy.typing.ArrayLike,
    alpha: float,
) -> tuple[Literal["accepted", "rejected", "equivalent", "undecided"], int | None]:
    """The decision of a statement and the draws which first showed it (since 0.42.0).

    `_decide` of `sbmlsim.uncertainty.testing`: the direction shown first, else the
    equivalence, else `undecided` without a number of draws.
    """

def stats_needed(
    estimate: float, n: int, p0: float, margin: float, alpha: float
) -> int | None:
    """The draws which decide a statement at its estimate (since 0.42.0).

    `_needed` of `sbmlsim.uncertainty.testing`, `None` beyond `STATS_MAX_NEEDED` and of no
    draws. Raises the `ValueError` and the `OverflowError` of `round` of python of an
    estimate which is not finite, and `ValueError` for a negative `n`.
    """

def stats_family_level(level: float, m: int) -> float:
    """The level of a statement in a report of `m` of them, Bonferroni (since 0.42.0)."""

def stats_group_means(
    values: numpy.typing.ArrayLike,
    size: int,
    groups: int,
    *,
    geometric: bool = False,
    seed: int,
) -> numpy.typing.NDArray[numpy.float64]:
    """The statistic of virtual groups of subjects of the predictions (since 0.42.0).

    `_group_means` of `sbmlsim.fit.variability` on the stream xoshiro256++ of sbmlsim-core:
    the subjects which are not finite at every data point are removed, groups of one are
    the subjects themselves, else `groups` groups of `size` subjects drawn with replacement,
    a row per group, their mean or their geometric mean; predictions at no data point give
    the rows without a draw. Raises `ValueError` for predictions which are not a matrix,
    numpy's for a negative size or number of groups and numpy's (`array is too big`) for
    groups whose members or statistics are past what an array holds. That is no check of the
    memory: as with numpy, the memory of a size which can be counted is the caller's.
    """

def stats_bands(
    distribution: numpy.typing.ArrayLike, qs: numpy.typing.ArrayLike
) -> numpy.typing.NDArray[numpy.float64]:
    """The bands of a distribution of groups, a row per data point (since 0.42.0).

    The quantiles of `predictive_check` of `sbmlsim.fit.variability`: numpy's linear
    quantiles `qs` of the finite values of every column, `nan` of a column without one.
    Raises `ValueError` for a distribution which is not a matrix, numpy's for a quantile
    outside `[0, 1]` and numpy's (`array is too big`) for bands past what an array holds.
    """

SAMPLING_EPS: float
"""The distance of the clipped probabilities 0 and 1 of an unbounded distribution from the
ends of the unit interval, 1e-12 (since 0.46.0)."""

SAMPLING_MAX_SIGMA: float
"""The largest sigma of a lognormal of distrib whose variance is a number, 26.0 (since
0.46.0)."""

SAMPLING_UNCERTAINTY_DIMENSION: str
"""The id of the dimension of the draws of the fitted parameters of a model, `uncertainty`
(since 0.46.0)."""

SAMPLING_DOMAIN: str
"""The name of the uncertainty of distrib which carries a domain, `domain` (since 0.46.0)."""

SAMPLING_TYPES: list[str]
"""The types of the distributions, sorted (since 0.46.0)."""

SAMPLING_ARGUMENTS: dict[str, tuple[int, ...]]
"""The distributions of distrib and their numbers of arguments (since 0.46.0)."""

SAMPLING_VALUE_SET_URL: dict[str, str]
"""The `definitionURL` which states the value set of a domain, by its name (since 0.46.0)."""

SAMPLING_DESIGN_CONTRACT: str
"""The contract of the request of a design, `design/1` (since 0.46.0)."""

SAMPLING_GENERATOR: str
"""The generator of the record of a design, `sbmlsim-core` (since 0.46.0)."""

SAMPLING_METHODS: list[str]
"""The methods of a design (since 0.46.0)."""

SAMPLING_CUBE_METHODS: list[str]
"""The methods whose unit cube follows from the record of the design (since 0.46.0)."""

SAMPLING_MAX_REDRAWS: int
"""How often the orders of the scores of Iman and Conover are drawn again (since 0.46.0)."""

SAMPLING_TAIL_RISE: float
"""The rise of the cost a closed side of a profile is continued to (since 0.46.0)."""

SAMPLING_TAIL_POINTS: int
"""The points of the quadratic tail of a closed side of a profile (since 0.46.0)."""

def sampling_ppf(
    distribution: Mapping[str, Any],
    u: numpy.typing.ArrayLike,
    reference: float | Mapping[str, Any] | None = None,
    *,
    units: Mapping[str, str] | None = None,
) -> tuple[numpy.typing.NDArray[numpy.float64], str | None]:
    """The values of a distribution at probabilities and their unit (since 0.46.0).

    `Distribution.ppf` of sbmlsim: the distribution is the dictionary of its `to_dict`, the
    reference of a relative distribution a number or a quantity `{"value", "unit"}`, and the
    values an array of the shape of `u`. Raises the `ValueError` and the `TypeError` of
    sbmlsim with their messages.
    """

def sampling_cdf(
    distribution: Mapping[str, Any],
    x: numpy.typing.ArrayLike,
    reference: float | Mapping[str, Any] | None = None,
    *,
    units: Mapping[str, str] | None = None,
) -> numpy.typing.NDArray[numpy.float64]:
    """The probabilities of values of a distribution, numbers in its unit (since 0.46.0)."""

def sampling_unit(
    distribution: Mapping[str, Any],
    reference: float | Mapping[str, Any] | None = None,
    *,
    units: Mapping[str, str] | None = None,
) -> str | None:
    """The unit of the values of a distribution, none without one (since 0.46.0)."""

def sampling_is_relative(
    distribution: Mapping[str, Any], *, units: Mapping[str, str] | None = None
) -> bool:
    """Whether the location of a distribution is the reference of its target (since 0.46.0)."""

def sampling_normalize(
    distribution: Mapping[str, Any], *, units: Mapping[str, str] | None = None
) -> dict[str, Any]:
    """The dictionary of a distribution checked as sbmlsim checks it (since 0.46.0)."""

def sampling_distribution_text(
    distribution: Mapping[str, Any], *, units: Mapping[str, str] | None = None
) -> str:
    """The `repr` of a distribution in sbmlsim (since 0.46.0)."""

def sampling_parse_distrib(formula: str) -> dict[str, Any]:
    """A formula of distrib parsed, `{"name", "args", "bounds"}` (since 0.46.0)."""

def sampling_support(formula: str) -> tuple[float, float]:
    """The values the draws of a formula of distrib can take (since 0.46.0)."""

def sampling_distribution_from_formula(formula: str) -> dict[str, Any]:
    """The dictionary of the distribution of a formula of distrib (since 0.46.0)."""

def sampling_domain(
    lower: float, upper: float, values: str = "continuous"
) -> dict[str, Any]:
    """The dictionary of a domain checked as sbmlsim checks it (since 0.46.0)."""

def sampling_domains(sbml: str) -> dict[str, dict[str, Any]]:
    """The domains the elements of the SBML of a model state, by their ids (since 0.46.0)."""

def sampling_clip_value(domain: Mapping[str, Any], value: float) -> float:
    """A value clipped to a domain (since 0.46.0)."""

def sampling_clip_interval(
    domain: Mapping[str, Any], lower: float, upper: float
) -> tuple[float, float, str | None]:
    """An interval clipped to a domain and the warning of a widened one (since 0.46.0)."""

def sampling_contains(domain: Mapping[str, Any], value: float) -> bool:
    """Whether a domain accepts a value (since 0.46.0)."""

def sampling_domain_text(domain: Mapping[str, Any]) -> str:
    """The interval notation of a domain, `[0, 3] integer` (since 0.46.0)."""

def sampling_design(request: Mapping[str, Any]) -> dict[str, Any]:
    """The design of a scan of a request of `design/1` (since 0.46.0)."""

SAMPLING_REFERENCE: str
"""The label of the point of the reference of a local design (since 0.46.0)."""

def sampling_local_index(
    record: Mapping[str, Any],
    labels: list[str],
    values: numpy.typing.ArrayLike,
    *,
    dim: str = "local",
) -> dict[str, Any]:
    """The local index of the values of the points of a local design (since 0.46.0)."""

def sampling_unit_cube(
    record: Mapping[str, Any], d: int
) -> numpy.typing.NDArray[numpy.float64]:
    """The points of the unit cube of a recorded design, `(n, d)` (since 0.46.0)."""

def sampling_profile_density(
    profile: Mapping[str, Any],
) -> tuple[numpy.typing.NDArray[numpy.float64], numpy.typing.NDArray[numpy.float64]]:
    """The points and the density of a profile in the space of its scale (since 0.46.0)."""

def sampling_draw_profile(
    x: numpy.typing.ArrayLike,
    density: numpy.typing.ArrayLike,
    u: numpy.typing.ArrayLike,
) -> numpy.typing.NDArray[numpy.float64]:
    """The draws of a piecewise linear density at probabilities (since 0.46.0)."""

def scan_reference_matrix(
    request: Mapping[str, Any],
    simulations: Sequence[Mapping[str, Any]],
    model: LoadedModel,
) -> numpy.typing.NDArray[numpy.float64]:
    """The time-zero magnitudes in model units for a batch of simulations."""

def scan_references_request(
    request: Mapping[str, Any], model: CompiledModel | LoadedModel | Mapping[str, Any]
) -> dict[str, Any]:
    """The request `simulation/1` of the references of `references/1` (since 0.46.0)."""

def scan_references_of(
    request: Mapping[str, Any],
    model: CompiledModel | LoadedModel | Mapping[str, Any],
    output: SimulationOutput,
) -> dict[str, float | dict[str, Any]]:
    """The references of the targets of a request from its output (since 0.46.0)."""

ODE_CONTRACT: str

class _EquationSystem:
    def __init__(
        self,
        source: bytes,
        documents: list[tuple[str, bytes]] | None = None,
        location: str = "./model.xml",
        max_expanded_elements: int = 10000,
    ) -> None: ...
    @staticmethod
    def from_path(path: str, max_expanded_elements: int = 10000) -> _EquationSystem: ...
    @property
    def model_id(self) -> str | None: ...
    def render(self, fmt: str, options: str) -> tuple[str, str]: ...
    def render_template(self, fmt: str, options: str, template: str) -> str: ...
    def typeset_json(self, links: str) -> str: ...

class UnitRegistry:
    """A registry of units, the units of pint in Rust (since 0.45.0).

    The class of `sbmlsim_core.units.Registry`: the builtin units of pint which sbmlsim uses,
    the units a caller defines and the unit ids of a model.
    """

    def __init__(self) -> None: ...
    def parse(self, expression: str) -> tuple[float, dict[str, float]]:
        """The factor of a unit expression to the root units of pint and its dimensions.

        The dimensions are keyed by the names of pint, `"[length]"`, with their exponents
        as floats; a dimensionless unit has none. Raises `UnitError`.
        """
    def factor(self, from_: str, to: str) -> float:
        """The factor which converts a value in the unit `from_` into the unit `to`.

        Raises `UnitError`, for two units of other dimensions naming both.
        """
    def convert(
        self,
        values: Iterable[float] | numpy.typing.NDArray[numpy.float64],
        from_: str,
        to: str,
    ) -> numpy.typing.NDArray[numpy.float64]:
        """Values converted from the unit `from_` into the unit `to`, as float64.

        Each value is multiplied by `factor(from_, to)`. Raises `UnitError`.
        """
    def convert_groups(
        self,
        values: numpy.typing.NDArray[numpy.float64],
        offsets: Sequence[int],
        conversions: Sequence[tuple[str, str]],
    ) -> numpy.typing.NDArray[numpy.float64]:
        """Convert each slice values[offsets[i]:offsets[i+1]] from one unit to another.

        The input must be contiguous and one-dimensional. The offsets partition it
        from zero to its length. Empty slices are allowed. Returns a new array.
        """
    def define(self, name: str, expression: str) -> None:
        """Defines a unit by an expression, `define("IU_insulin", "0.0347 * mg")`.

        Raises `UnitError` for a name which is a unit of another value already.
        """
    def with_model_units(
        self,
        units: Mapping[str, str] | None = None,
        unit_ids: Mapping[str, str] | None = None,
    ) -> UnitRegistry:
        """A copy with the units of a model.

        `units` are the unit expressions of its entities by id (`unit_of`), `unit_ids` its
        unit ids with their expressions, which name units in every expression the copy
        parses.
        """
    def unit_of(self, entity: str) -> str | None:
        """The unit expression of an entity of the model, none without one."""

UNCERTAINTY_PROPAGATION_CONTRACT: str
"""The contract of a propagation, `propagation/1` (since 0.46.0)."""

UNCERTAINTY_DESIGNS: list[str]
"""The designs of the draws of a propagation (since 0.46.0)."""

UNCERTAINTY_QUANTILES: list[float]
"""The quantiles of a summary by default (since 0.46.0)."""

UNCERTAINTY_REL_TOL: float
"""The tolerance of the adaptive number of draws by default (since 0.46.0)."""

UNCERTAINTY_N_START: int
"""The draws of the first round of the adaptive number of draws by default (since 0.46.0)."""

UNCERTAINTY_N_MAX: int
"""The most draws of the adaptive number of draws by default (since 0.46.0)."""

UNCERTAINTY_MARGIN: float
"""The margin of the threshold of a hypothesis by default (since 0.46.0)."""

UNCERTAINTY_MOMENTS_RTOL: float
"""The relative tolerance of an integral of the moments of a distribution (since 0.46.0)."""

UNCERTAINTY_MOMENTS_MAX_INTERVALS: int
"""The most subintervals of an integral of the moments of a distribution (since 0.46.0)."""

class UncertaintyPropagation:
    """A propagation of `propagation/1`, driven by its asks and tells (since 0.46.0)."""

    def __init__(self, request: Mapping[str, Any]) -> None: ...
    def ask(self) -> dict[str, Any]:
        """The next ask: draws of a block of a scenario, the pending blocks or done."""
    def tell(
        self,
        start: int,
        stop: int,
        outputs: Mapping[str, Mapping[str, numpy.typing.ArrayLike]],
    ) -> None:
        """Tells the outputs of the draws `start..stop` in every scenario."""
    def summary(
        self,
        outputs: list[str] | None = None,
        quantiles: list[float] | None = None,
        level: float = 0.95,
    ) -> list[dict[str, Any]]:
        """The summaries of the outputs with their Monte Carlo errors."""
    def report(self) -> list[dict[str, Any]]:
        """The report of the hypotheses."""
    def record(self) -> dict[str, Any]:
        """The record of the propagation."""
    def rounds(self) -> list[dict[str, Any]]:
        """The rounds of the adaptive number of draws."""
    @property
    def warnings(self) -> list[str]:
        """The warnings, which sbmlsim logs."""
    @property
    def n(self) -> int:
        """The number of draws."""
    @property
    def outputs(self) -> list[str]:
        """The outputs told, in the order of the first tell."""

def uncertainty_moments(
    distribution: Mapping[str, Any],
    unit: str | None = None,
    *,
    units: Mapping[str, str] | None = None,
) -> tuple[float, float, list[str]]:
    """The mean, the standard deviation and the warnings of a distribution (since 0.46.0)."""

UNCERTAINTY_MOMENTS_WARN_TOLERANCE: float
"""The tolerance of `quad` below which an integral of the moments warns (since 0.46.0)."""

def sciml_predict(
    yaml: bytes,
    inputs: list[numpy.typing.ArrayLike],
    weights: bytes | None = None,
    *,
    dropout_mean: bool = False,
) -> list[numpy.typing.NDArray[numpy.float64]]: ...
def sciml_layer(
    kind: str,
    args: dict,
    arrays: dict[str, numpy.typing.ArrayLike],
    input: numpy.typing.ArrayLike,
) -> numpy.typing.NDArray[numpy.float64]: ...
def sciml_nominal(
    path: str | Path,
) -> dict[str, numpy.typing.NDArray[numpy.float64]]: ...
def gaussian_kde_1d(
    sample: numpy.typing.ArrayLike, points: numpy.typing.ArrayLike
) -> numpy.typing.NDArray[numpy.float64]: ...
def single_linkage_order(
    values: numpy.typing.ArrayLike,
) -> numpy.typing.NDArray[numpy.int32]: ...
def interpolation_envelope(
    times: numpy.typing.ArrayLike,
    values: numpy.typing.ArrayLike,
    at: numpy.typing.ArrayLike,
) -> tuple[
    numpy.typing.NDArray[numpy.float64],
    numpy.typing.NDArray[numpy.float64],
    numpy.typing.NDArray[numpy.float64],
]: ...

class PriorDensity:
    def __init__(
        self, distribution: str, parameters: Sequence[float], lower: float, upper: float
    ) -> None: ...
    def __call__(
        self, values: numpy.typing.NDArray[numpy.float64]
    ) -> numpy.typing.NDArray[numpy.float64]: ...

def prior_whitening(matrix: list[list[float]]) -> tuple[list[list[float]], float]: ...
