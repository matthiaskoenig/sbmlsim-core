// The engine side of the dashboard: it opens a PEtab v2 problem with the inline host of
// sbmlsim-core on a pool of workers and fits it. It knows nothing of the page, so the worker of
// the dashboard and a test drive the same code; the host comes in as `core`, the object the
// inline build defines (`sbmlsimCore`).

/** The statuses of a run which reached a tolerance of its own, not a stop from outside: `FIT_CONVERGED` of the host. */
export const CONVERGED = new Set([
  "SolverConverged",
  "RelativeCostTolerance",
  "RelativeParamTolerance",
  "RelativeCostAndParamTolerance",
  "PopulationConverged",
  "GradientTolerance",
  "RelativeGradientTolerance",
  "ProjectedGradientTolerance",
  "ParamTolerance",
  "CostTolerance",
  "SimplexTolerance",
  "CmaEsTolerance",
  "RhoTolerance",
  "MeshTolerance",
]);

/** The summary of an open problem, which the page shows: plain data, which a worker posts. */
export function summaryOf(problem) {
  return {
    models: [...problem.models],
    measurements: problem.nMeasurements,
    simulations: problem.nSimulations,
    parameters: problem.parameters.map((id, k) => ({
      id,
      nominal: problem.nominal[k],
      lower: problem.lower[k],
      upper: problem.upper[k],
    })),
    defaults: { ...problem.defaults },
    tables: problem.tables,
  };
}

/**
 * Opens a problem on a pool of workers, or on the thread of the caller where no pool can be made.
 *
 * @param {object} options
 * @param {object} options.core the inline host of sbmlsim-core
 * @param {{engine: BufferSource, mathlib: BufferSource, compiler: BufferSource}} options.wasm
 * @param {Record<string, string>} options.files the files of the problem by their names
 * @param {string} [options.yaml] the name of its YAML
 * @param {number} [options.workers] the workers of the pool
 * @param {() => Worker} [options.createWorker] how a worker of the pool is made
 * @param {object} [options.options] the options of `openPetab` (the tolerances of the integrator)
 * @returns {Promise<{problem: object, summary: object, workers: number, fallback: string|null,
 *   close: () => Promise<void>}>}
 */
export async function openProblem({ core, wasm, files, yaml, workers, createWorker, options = {} }) {
  const compiler = await core.createCompiler({ compiler: wasm.compiler });
  const spawn = createWorker ?? core.blobWorkers();
  let pool = null;
  let runtime = null;
  let fallback = null;
  try {
    // a pool makes its workers at its first simulation: one worker made and stopped here finds
    // a browser which does not let a worker start a worker before the fit, not in its middle
    const probe = spawn();
    await Promise.resolve(probe.terminate?.()).catch(() => {});
    pool = await core.createPool({
      engine: wasm.engine,
      mathlib: wasm.mathlib,
      createWorker: spawn,
      ...(workers === undefined ? {} : { workers }),
    });
  } catch (error) {
    fallback = `This browser did not allow a pool of workers (${error.message}): the simulations run on one worker.`;
    runtime = await core.createRuntime({ engine: wasm.engine, mathlib: wasm.mathlib });
  }
  let problem;
  try {
    problem = await core.openPetab({ compiler, ...(pool ? { pool } : { runtime }), files, yaml, options });
  } catch (error) {
    if (pool) await pool.close();
    throw error;
  }
  return {
    problem,
    summary: summaryOf(problem),
    workers: pool ? pool.size : 1,
    fallback,
    async close() {
      problem.close();
      if (pool) await pool.close();
    },
  };
}

/** A run of `problem.fit` as plain data, with its index and whether it converged. */
function runOf(run, index) {
  return {
    index,
    x: Array.from(run.x),
    objective: run.objective,
    cost: run.cost,
    offset: run.offset,
    iterations: run.iterations,
    evaluations: run.evaluations,
    jacobians: run.jacobians,
    simulations: run.simulations,
    status: run.status,
    polishStatus: run.polishStatus,
    converged: CONVERGED.has(run.status),
    start: Array.from(run.start),
    trace: Array.from(run.trace),
    error: run.error ?? null,
  };
}

/**
 * Fits a problem from all of its starts at once, the simulations of every start on the pool
 * beside each other.
 *
 * @param {object} options
 * @param {object} options.problem the problem of `openProblem`
 * @param {object} options.options the options of `problem.fit` (`starts`, `seed`, the optimizer)
 * @param {AbortSignal} [options.signal] stops every start at its next step
 * @param {(step: object) => void} [options.onStep] every step of every start, see `problem.fit`
 * @returns {Promise<{best: object, runs: object[], stopped: boolean, seconds: number}>} the
 *   runs in the order of their starts, the best the one of the lowest objective, and whether a
 *   cancel or the time limit stopped the fit
 */
export async function runFit({ problem, options, signal, onStep }) {
  const { starts = 1, seed = 0, ...rest } = options;
  const points = problem.starts(starts, seed);
  const began = performance.now();
  const fit = await problem.fit({ ...rest, starts: points, ...(signal ? { signal } : {}), ...(onStep ? { onStep } : {}) });
  const runs = fit.runs.map(runOf);
  const best = runs.reduce((a, b) => (b.objective < a.objective || Number.isNaN(a.objective) ? b : a));
  return {
    best,
    runs,
    stopped: Boolean(signal?.aborted) || runs.some(({ status }) => status === "UserRequested"),
    seconds: (performance.now() - began) / 1000,
  };
}

/** The evaluation of the best point as plain data, which a worker posts. */
function plainEvaluation(evaluation) {
  return {
    llh: evaluation.llh,
    chi2: evaluation.chi2,
    logPrior: evaluation.logPrior,
    unnormLogPosterior: evaluation.unnormLogPosterior,
    simulated: Array.from(evaluation.simulated),
    sigma: Array.from(evaluation.sigma),
    logLikelihoods: Array.from(evaluation.logLikelihoods),
    failures: evaluation.failures,
  };
}

/**
 * The problem a page has open and its fits: what the worker of the dashboard runs. A problem
 * replaces the open one only once it opened, so a problem which is refused leaves the open one
 * as it was.
 *
 * @param {object} options
 * @param {object} options.core the inline host of sbmlsim-core
 * @param {{engine: BufferSource, mathlib: BufferSource, compiler: BufferSource}} options.wasm
 * @param {() => Worker} [options.createWorker] how a worker of the pool is made
 */
export function createSession({ core, wasm, createWorker }) {
  let opened = null;
  return {
    /** The open problem, `null` before one opened. */
    get problem() {
      return opened?.problem ?? null;
    },

    /** Opens a problem: `{ summary, workers, fallback }`; see `openProblem`. */
    async open({ files, yaml, workers, options }) {
      const next = await openProblem({ core, wasm, files, yaml, workers, createWorker, options });
      const previous = opened;
      opened = next;
      await previous?.close();
      return { summary: next.summary, workers: next.workers, fallback: next.fallback };
    },

    /**
     * Fits the open problem (`runFit`) and evaluates its best point: the result with its
     * `evaluation`, or `null` and the `evaluationError` where the evaluation failed.
     */
    async fit({ options, signal, onStep, onStage }) {
      if (!opened) throw new Error("no problem is open");
      const result = await runFit({ problem: opened.problem, options, signal, onStep });
      onStage?.("Evaluating the best fit");
      try {
        return { ...result, evaluation: plainEvaluation(await opened.problem.evaluate(result.best.x)), evaluationError: null };
      } catch (error) {
        return { ...result, evaluation: null, evaluationError: error.message };
      }
    },

    async close() {
      const previous = opened;
      opened = null;
      await previous?.close();
    },
  };
}
