// The worker a problem is opened and fitted in: it compiles the models and runs the optimizer,
// whose simulations run on a pool of workers of its own, so the page stays responsive during a
// fit. A module worker, as Vite serves it in development and builds it; the inline host of
// sbmlsim-core, a classic script whose URL and the URL of the runtime the page sends with its
// first message, runs in its global scope (an indirect eval, the `importScripts` of a module).

import { openProblem, runFit } from "../core/fitcore.js";

/** How often the steps of a fit are posted to the page, in milliseconds. */
const FLUSH_MS = 100;

let core = null;
let wasm = null;
let opened = null;
let controller = null;

function post(kind, fields = {}) {
  self.postMessage({ kind, ...fields });
}

async function bytes(url) {
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`${url} did not load (${answer.status})`);
  return new Uint8Array(await answer.arrayBuffer());
}

/** Loads the host and the runtime once. */
async function load({ hostUrl, runtimeUrl }) {
  if (core) return;
  post("stage", { text: "Loading the engine" });
  const answer = await fetch(hostUrl);
  if (!answer.ok) throw new Error(`${hostUrl} did not load (${answer.status})`);
  // the script defines `sbmlsimCore` in the global scope, as `importScripts` would
  (0, eval)(`${await answer.text()}\n//# sourceURL=${hostUrl}`);
  core = self.sbmlsimCore;
  if (!core) throw new Error(`${hostUrl} is no inline build of sbmlsim-core`);
  const [engine, mathlib, compiler] = await Promise.all(
    ["engine", "mathlib", "compiler"].map((name) => bytes(new URL(`${name}.wasm`, runtimeUrl))),
  );
  wasm = { engine, mathlib, compiler };
}

async function open(message) {
  await load(message);
  if (opened) {
    await opened.close();
    opened = null;
  }
  post("stage", { text: "Reading the problem and compiling its models" });
  opened = await openProblem({
    core,
    wasm,
    files: message.files,
    yaml: message.yaml,
    workers: message.workers,
    options: message.options,
  });
  post("opened", { summary: opened.summary, workers: opened.workers, fallback: opened.fallback });
}

/** A typed array of an evaluation as a plain array. */
const plain = (values) => Array.from(values);

async function fit({ options }) {
  if (!opened) throw new Error("no problem is open");
  controller = new AbortController();
  let pending = [];
  let timer = null;
  const flush = () => {
    timer = null;
    if (pending.length === 0) return;
    post("steps", { steps: pending });
    pending = [];
  };
  try {
    const result = await runFit({
      problem: opened.problem,
      options,
      signal: controller.signal,
      onStep: (step) => {
        pending.push(step);
        timer ??= setTimeout(flush, FLUSH_MS);
      },
    });
    clearTimeout(timer);
    flush();
    post("stage", { text: "Evaluating the best fit" });
    const evaluation = await opened.problem.evaluate(result.best.x);
    post("done", {
      result: {
        ...result,
        evaluation: {
          llh: evaluation.llh,
          chi2: evaluation.chi2,
          logPrior: evaluation.logPrior,
          unnormLogPosterior: evaluation.unnormLogPosterior,
          simulated: plain(evaluation.simulated),
          sigma: plain(evaluation.sigma),
          logLikelihoods: plain(evaluation.logLikelihoods),
          failures: evaluation.failures,
        },
      },
    });
  } finally {
    clearTimeout(timer);
    controller = null;
  }
}

self.onmessage = async ({ data }) => {
  try {
    if (data.kind === "open") await open(data);
    else if (data.kind === "fit") await fit(data);
    else if (data.kind === "cancel") controller?.abort();
    else throw new Error(`the worker does not know the message ${data.kind}`);
  } catch (error) {
    post("failed", { on: data.kind, name: error?.name ?? "Error", message: error?.message ?? String(error) });
  }
};
