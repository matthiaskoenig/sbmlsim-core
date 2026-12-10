// The client of the worker of the fit (`worker/fit.worker.js`): it opens a problem, fits it,
// analyses a point of it and cancels what runs. One request at a time; the worker is made at the
// first one.

import { runtimeUrl } from "./runtime.js";

/**
 * A refusal of the worker, with the name of the error (`PetabError`, ...) and its message;
 * `lost` for a worker which stopped, and with it the problem it had open.
 */
export class EngineError extends Error {
  constructor(name, message, { lost = false } = {}) {
    super(message);
    this.name = name;
    this.lost = lost;
  }
}

export class Engine {
  constructor() {
    this.worker = null;
    this.pending = null;
    this.handlers = {};
  }

  /** The worker, made once. */
  get thread() {
    if (!this.worker) {
      this.worker = new Worker(new URL("./worker/fit.worker.js", import.meta.url), { name: "petab-fit", type: "module" });
      this.worker.onmessage = ({ data }) => this.receive(data);
      this.worker.onerror = (event) => {
        event.preventDefault?.();
        this.settle(new EngineError("Error", `The worker of the fit stopped: ${event.message || "no message"}`, { lost: true }));
        this.worker?.terminate();
        this.worker = null;
      };
    }
    return this.worker;
  }

  receive(message) {
    const { kind } = message;
    if (kind === "stage") this.handlers.onStage?.(message.text);
    else if (kind === "steps") this.handlers.onSteps?.(message.steps);
    else if (kind === "points") this.handlers.onPoints?.(message.points);
    else if (kind === "minimum") this.handlers.onMinimum?.(message.minimum);
    else if (kind === "progress") this.handlers.onProgress?.(message.progress);
    else if (kind === "opened") this.settle(null, message);
    else if (kind === "done") this.settle(null, message.result);
    else if (kind === "failed") this.settle(new EngineError(message.name, message.message));
  }

  settle(error, value) {
    const pending = this.pending;
    this.pending = null;
    this.handlers = {};
    if (!pending) return;
    if (error) pending.reject(error);
    else pending.resolve(value);
  }

  request(message, handlers) {
    if (this.pending) return Promise.reject(new EngineError("Error", "The engine is busy."));
    return new Promise((resolve, reject) => {
      this.pending = { resolve, reject };
      this.handlers = handlers;
      this.thread.postMessage(message);
    });
  }

  /**
   * Opens a problem: `{ summary, workers, fallback }`.
   *
   * @param {{files: Record<string, string>, yaml: string, workers?: number, options?: object}} problem
   * @param {{onStage?: (text: string) => void}} [handlers]
   */
  open({ files, yaml, workers, options }, handlers = {}) {
    return this.request(
      {
        kind: "open",
        hostUrl: runtimeUrl("sbmlsim-core.js"),
        runtimeUrl: runtimeUrl(),
        files,
        yaml,
        workers,
        options,
      },
      handlers,
    );
  }

  /**
   * Fits the open problem: the result of `runFit` with the `evaluation` of its best point.
   *
   * @param {object} options the options of `problem.fit`
   * @param {{onStage?: (text: string) => void, onSteps?: (steps: object[]) => void}} [handlers]
   */
  fit(options, handlers = {}) {
    return this.request({ kind: "fit", options }, handlers);
  }

  /**
   * The Fisher information at a point (`problem.fisher`).
   *
   * @param {number[]} x the point
   * @param {object} options the options of `problem.fisher`
   */
  fisher(x, options, handlers = {}) {
    return this.request({ kind: "fisher", x, options }, handlers);
  }

  /**
   * The profiles at a point (`problem.profile`): the objective of the point, then its points
   * in batches as they are walked.
   *
   * @param {number[]} x the point
   * @param {object} options the options of `problem.profile`
   * @param {{minimum?: number|null, onStage?: (text: string) => void,
   *   onMinimum?: (objective: number) => void, onPoints?: (points: object[]) => void}} [handlers]
   *   the objective of the point where it is known, which the engine evaluates without, and
   *   the handlers
   */
  profile(x, options, { minimum = null, ...handlers } = {}) {
    return this.request({ kind: "profile", x, minimum, options }, handlers);
  }

  /**
   * The global sensitivity over the bounds (`problem.sensitivity`).
   *
   * @param {object} options the options of `problem.sensitivity`
   * @param {{onProgress?: (progress: {done: number, total: number, seconds: number}) => void}} [handlers]
   */
  sensitivity(options, handlers = {}) {
    return this.request({ kind: "sensitivity", options }, handlers);
  }

  /** Stops the running fit or analysis at its next step. */
  cancel() {
    this.worker?.postMessage({ kind: "cancel" });
  }
}
