// The worker a problem is opened, fitted and analysed in: it compiles the models and runs the
// optimizer and the analyses, whose simulations run on a pool of workers of its own, so the page
// stays responsive during a fit or an analysis. A module worker, as Vite serves it in development and builds it; the inline host of
// sbmlsim-core, a classic script whose URL and the URL of the runtime the page sends with its
// first message, runs in its global scope (an indirect eval, the `importScripts` of a module).
// What it runs is the session of `core/fitcore.js`; this file only carries the messages.

import { createSession } from "../core/fitcore.js";

/** How often the steps of a fit and the points of a profile are posted to the page, in milliseconds. */
const FLUSH_MS = 100;

let session = null;
let controller = null;

function post(kind, fields = {}) {
  self.postMessage({ kind, ...fields });
}

async function bytes(url) {
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`${url} did not load (${answer.status})`);
  return new Uint8Array(await answer.arrayBuffer());
}

/** The session, made once the host and the runtime loaded; a load which failed is tried again. */
async function load({ hostUrl, runtimeUrl }) {
  if (session) return session;
  post("stage", { text: "Loading the engine" });
  const answer = await fetch(hostUrl);
  if (!answer.ok) throw new Error(`${hostUrl} did not load (${answer.status})`);
  // the script defines `sbmlsimCore` in the global scope, as `importScripts` would
  (0, eval)(`${await answer.text()}\n//# sourceURL=${hostUrl}`);
  const core = self.sbmlsimCore;
  if (!core) throw new Error(`${hostUrl} is no inline build of sbmlsim-core`);
  const [engine, mathlib, compiler] = await Promise.all(
    ["engine", "mathlib", "compiler"].map((name) => bytes(new URL(`${name}.wasm`, runtimeUrl))),
  );
  session = createSession({ core, wasm: { engine, mathlib, compiler } });
  return session;
}

async function open(message) {
  const current = await load(message);
  post("stage", { text: "Reading the problem and compiling its models" });
  const opened = await current.open(message);
  post("opened", opened);
}

/**
 * Runs `work` with the signal of a cancel: the items it queues are posted as `kind` every
 * `FLUSH_MS` and before a stage, its result as `done`. The items of a run which a cancel stopped
 * are posted too, so the page keeps what was done.
 */
async function cancellable(kind, work) {
  if (!session) throw new Error("no problem is open");
  controller = new AbortController();
  let pending = [];
  let timer = null;
  const flush = () => {
    clearTimeout(timer);
    timer = null;
    if (pending.length === 0) return;
    post(kind, { [kind]: pending });
    pending = [];
  };
  const queue = (item) => {
    pending.push(item);
    timer ??= setTimeout(flush, FLUSH_MS);
  };
  const onStage = (text) => {
    flush();
    post("stage", { text });
  };
  try {
    const result = await work({ signal: controller.signal, queue, onStage });
    flush();
    post("done", { result });
  } finally {
    flush();
    controller = null;
  }
}

const fit = ({ options }) =>
  cancellable("steps", ({ signal, queue, onStage }) => session.fit({ options, signal, onStep: queue, onStage }));

const fisher = ({ x, options }) => cancellable("points", ({ signal }) => session.fisher({ x, options, signal }));

const profile = ({ x, minimum, options }) =>
  cancellable("points", ({ signal, queue, onStage }) =>
    session.profile({ x, minimum, options, signal, onPoint: queue, onMinimum: (minimum) => post("minimum", { minimum }), onStage }),
  );

const sensitivity = ({ options }) =>
  cancellable("points", ({ signal }) => session.sensitivity({ options, signal, onProgress: (progress) => post("progress", { progress }) }));

const HANDLERS = { open, fit, fisher, profile, sensitivity };

self.onmessage = async ({ data }) => {
  try {
    if (data.kind === "cancel") controller?.abort();
    else if (HANDLERS[data.kind]) await HANDLERS[data.kind](data);
    else throw new Error(`the worker does not know the message ${data.kind}`);
  } catch (error) {
    post("failed", { on: data.kind, name: error?.name ?? "Error", message: error?.message ?? String(error) });
  }
};
