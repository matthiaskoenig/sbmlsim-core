<script setup>
// The result of the last fit: its metrics, the best parameters within their bounds, every run,
// and the plots of the fit report (`reportFigures`, the seam of sbmlsim-fitplots).
import { computed, inject, shallowRef, watch } from "vue";

import { columnFormat, formatDuration, formatNumber } from "../core/format.js";
import { REPORT_PLOTS, reportFigures } from "../core/report.js";
import FigureView from "./FigureView.vue";
import Icon from "./Icon.vue";

const { state } = inject("store");
const result = computed(() => state.result);
const summary = computed(() => state.problem.summary);

/** The objectives of the runs, the best one of the metrics with them: one format. */
const objectiveText = computed(() => columnFormat(result.value.runs.map(({ objective }) => objective), 7));

const metrics = computed(() => {
  const { best, runs, seconds, evaluation } = result.value;
  const converged = runs.filter(({ converged }) => converged).length;
  return [
    ["Best objective", objectiveText.value(best.objective), "negative log-likelihood (posterior with priors)"],
    ["Log-likelihood", objectiveText.value(evaluation?.llh ?? null), null],
    ["χ²", columnFormat([evaluation?.chi2], 6)(evaluation?.chi2 ?? null), null],
    ["Converged", `${converged} / ${runs.length}`, "runs which reached a tolerance"],
    ["Simulations", runs.reduce((n, run) => n + run.simulations, 0).toLocaleString("en"), null],
    ["Time", formatDuration(seconds), null],
  ];
});

const reference = computed(() => {
  const known = state.problem.example?.reference;
  if (!known || !result.value.evaluation) return null;
  const llh = result.value.evaluation.llh;
  return { ...known, difference: llh - known.llh };
});

/** The position of a value in its bounds, from 0 to 1, on a log axis for positive bounds of decades. */
function position(value, lower, upper) {
  const log = lower > 0 && upper / lower >= 100;
  const [a, b, v] = log ? [Math.log10(lower), Math.log10(upper), Math.log10(Math.max(value, lower))] : [lower, upper, value];
  if (!(b > a)) return 0.5;
  return Math.min(1, Math.max(0, (v - a) / (b - a)));
}

/** The fitted values in one format, and the bounds in another. */
const valueText = computed(() => columnFormat(Array.from(result.value.best.x), 5));
const boundText = computed(() => columnFormat(summary.value.parameters.flatMap(({ lower, upper }) => [lower, upper]), 3));

const parameters = computed(() =>
  summary.value.parameters.map((parameter, k) => {
    const value = result.value.best.x[k];
    const at = position(value, parameter.lower, parameter.upper);
    return { ...parameter, value, at, edge: at < 0.005 || at > 0.995 };
  }),
);

/** The runs by objective, the ones of no finite objective (failed starts) last, in their order. */
const runs = computed(() =>
  [...result.value.runs].sort((a, b) => {
    const [x, y] = [a.objective, b.objective].map((value) => (Number.isFinite(value) ? value : Infinity));
    return x === y ? a.index - b.index : x < y ? -1 : 1;
  }),
);

const figures = shallowRef([]);
watch(
  result,
  async (current) => {
    figures.value = [];
    const drawn = await reportFigures({ summary: summary.value, result: current, evaluation: current.evaluation });
    if (state.result === current) figures.value = drawn;
  },
  { immediate: true },
);
const slots = computed(() =>
  REPORT_PLOTS.map((plot) => ({ ...plot, figure: figures.value.find(({ key }) => key === plot.key) ?? null })),
);

function download() {
  const payload = {
    problem: state.problem.title,
    parameters: summary.value.parameters.map(({ id }) => id),
    settings: { ...state.settings },
    result: result.value,
  };
  const blob = new Blob([JSON.stringify(payload, null, 2)], { type: "application/json" });
  const link = document.createElement("a");
  link.href = URL.createObjectURL(blob);
  link.download = `${state.problem.title.replace(/[^\w.-]+/g, "_")}-fit.json`;
  link.click();
  // released once the browser took the download, which a release right after the click cancels
  setTimeout(() => URL.revokeObjectURL(link.href), 10000);
}
</script>

<template>
  <div class="results">
    <div v-if="result.stopped" class="alert warn">
      <Icon name="alert" />
      <div>
        <p class="alert-title">The fit was stopped</p>
        <p class="alert-message">The runs end at the best point they reached when they were stopped.</p>
      </div>
    </div>
    <div v-if="result.evaluationError" class="alert warn">
      <Icon name="alert" />
      <div>
        <p class="alert-title">The best point could not be evaluated</p>
        <p class="alert-message">{{ result.evaluationError }}</p>
      </div>
    </div>
    <div v-if="result.evaluation?.failures.length > 0" class="alert warn">
      <Icon name="alert" />
      <div>
        <p class="alert-title">{{ result.evaluation.failures.length }} simulations failed at the best point</p>
        <p class="alert-message">{{ result.evaluation.failures[0].message }}</p>
      </div>
    </div>

    <section class="card">
      <div class="card-head">
        <h2>Best fit</h2>
        <button class="button small" type="button" @click="download"><Icon name="download" />JSON</button>
      </div>
      <div class="card-body">
        <dl class="metrics">
          <div v-for="[label, value, hint] in metrics" :key="label" :title="hint ?? undefined">
            <dt>{{ label }}</dt>
            <dd>{{ value }}</dd>
          </div>
        </dl>
        <p v-if="reference" class="reference card-note">
          {{ reference.kind === "optimum" ? "The best known log-likelihood" : "The log-likelihood at the nominal values" }} is
          <b>{{ reference.llh }}</b>; this fit is
          <b :class="reference.difference >= -0.1 ? 'good' : 'off'">{{ reference.difference >= 0 ? "+" : "" }}{{ formatNumber(reference.difference, 3) }}</b>
          from it.
        </p>
      </div>
    </section>

    <div class="two">
      <section class="card">
        <div class="card-head"><h2>Parameters</h2><span class="card-note">best fit within the bounds</span></div>
        <div class="scroll">
          <table class="grid">
            <thead>
              <tr><th>Parameter</th><th class="num">Value</th><th class="bounds-head">Bounds</th></tr>
            </thead>
            <tbody>
              <tr v-for="parameter in parameters" :key="parameter.id">
                <td class="mono id">{{ parameter.id }}</td>
                <td class="num mono">{{ valueText(parameter.value) }}</td>
                <td>
                  <div class="bounds">
                    <span class="bound num">{{ boundText(parameter.lower) }}</span>
                    <span class="track" :title="parameter.edge ? 'at a bound' : undefined">
                      <span class="dot" :class="{ edge: parameter.edge }" :style="{ left: `${parameter.at * 100}%` }"></span>
                    </span>
                    <span class="bound num">{{ boundText(parameter.upper) }}</span>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <section class="card">
        <div class="card-head"><h2>Runs</h2><span class="card-note">sorted by objective</span></div>
        <div class="scroll">
          <table class="grid">
            <thead>
              <tr>
                <th class="num">#</th><th class="num">Start</th><th class="num">Objective</th>
                <th class="num">Iter.</th><th class="num">Sims</th><th>Status</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="(run, rank) in runs" :key="run.index" :class="{ best: run.index === result.best.index }">
                <td class="num faint">{{ rank + 1 }}</td>
                <td class="num">{{ run.index + 1 }}</td>
                <td class="num mono">{{ objectiveText(run.objective) }}</td>
                <td class="num">{{ run.iterations }}</td>
                <td class="num">{{ run.simulations.toLocaleString("en") }}</td>
                <td>
                  <span class="badge" :class="run.converged ? 'ok' : run.error ? 'danger' : 'warn'" :title="run.error ?? undefined">
                    {{ run.status }}
                  </span>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>
    </div>

    <section>
      <h2 class="section">Fit report</h2>
      <div class="report">
        <article v-for="slot in slots" :key="slot.key" class="card plot" :class="{ placeholder: !slot.figure }">
          <div class="card-head"><h3>{{ slot.title }}</h3></div>
          <FigureView v-if="slot.figure" :spec="slot.figure.spec" :height="300" :label="slot.title" />
          <div v-else class="empty">
            <Icon name="chart" />
            <span>{{ slot.note }}</span>
            <span class="soon">Not drawn yet</span>
          </div>
        </article>
      </div>
    </section>
  </div>
</template>

<style scoped>
.results {
  display: grid;
  gap: 1.25rem;
}

.metrics {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(9rem, 1fr));
  gap: 0.75rem;
  margin: 0;
}

.metrics div {
  padding: 0.6rem 0.85rem;
  border-radius: var(--radius-small);
  background: var(--surface);
}

.metrics dt {
  font-size: 0.78rem;
  color: var(--muted);
}

.metrics dd {
  margin: 0.1rem 0 0;
  font-size: 1.2rem;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.reference {
  margin: 0.85rem 0 0;
}

.good {
  color: var(--ok);
}

.off {
  color: var(--warn);
}

.two {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 1.25rem;
  align-items: start;
}

.scroll {
  max-height: 28rem;
  overflow: auto;
}

.grid {
  width: 100%;
  border-collapse: separate;
  border-spacing: 0;
  font-size: 0.86rem;
}

.grid th {
  position: sticky;
  top: 0;
  z-index: 1;
  padding: 0.45rem 0.85rem;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
  text-align: left;
  font-size: 0.78rem;
  font-weight: 600;
  color: var(--muted);
  white-space: nowrap;
}

.grid th.num {
  text-align: right;
}

.grid td {
  padding: 0.38rem 0.85rem;
  border-bottom: 1px solid var(--border);
}

.grid tr:last-child td {
  border-bottom: 0;
}

.grid tr.best td {
  background: var(--accent-softer);
}

.id {
  overflow-wrap: break-word;
}

.faint {
  color: var(--faint);
}

.bounds-head {
  text-align: center !important;
}

.bounds {
  display: flex;
  align-items: center;
  gap: 0.5rem;
  min-width: 13rem;
}

.bound {
  width: 3.6rem;
  font-size: 0.75rem;
  color: var(--faint);
}

.bound:first-child {
  text-align: right;
}

.bound:last-child {
  text-align: left;
}

.track {
  position: relative;
  flex: 1;
  height: 4px;
  border-radius: 2px;
  background: var(--surface-strong);
}

.dot {
  position: absolute;
  top: 50%;
  width: 0.7rem;
  height: 0.7rem;
  border-radius: 50%;
  background: var(--accent);
  border: 2px solid var(--raised);
  transform: translate(-50%, -50%);
}

.dot.edge {
  background: var(--warn);
}

.report {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(100%, 22rem), 1fr));
  gap: 0.9rem;
}

.plot h3 {
  font-size: 0.9rem;
}

.plot.placeholder {
  box-shadow: none;
  border-style: dashed;
  background: transparent;
}

.plot .empty {
  padding: 1.75rem 1rem;
  font-size: 0.86rem;
}

.soon {
  font-size: 0.75rem;
  color: var(--faint);
}

@media (max-width: 960px) {
  .two {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
