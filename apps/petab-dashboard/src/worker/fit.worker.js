// The worker a problem is opened and fitted in: it compiles the models and runs the optimizer,
// whose simulations run on a pool of workers of its own, so the page stays responsive during a
// fit. A module worker, as Vite serves it in development and builds it; the inline host of
// sbmlsim-core, a classic script whose URL and the URL of the runtime the page sends with its
// first message, runs in its global scope (an indirect eval, the `importScripts` of a module).
// What it runs is the session of `core/fitcore.js`; this file only carries the messages.

import { createSession } from "../core/fitcore.js";

/** How often the steps of a fit are posted to the page, in milliseconds. */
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

async function fit({ options }) {
  if (!session) throw new Error("no problem is open");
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
    const result = await session.fit({
      options,
      signal: controller.signal,
      onStep: (step) => {
        pending.push(step);
        timer ??= setTimeout(flush, FLUSH_MS);
      },
      onStage: (text) => {
        clearTimeout(timer);
        flush();
        post("stage", { text });
      },
    });
    post("done", { result });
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
